use super::*;
use soroban_sdk::testutils::{Address as _, MockAuth, MockAuthInvoke};
use soroban_sdk::{vec, IntoVal};

struct Fx {
    env: Env,
    client: AgentPactClient<'static>,
    token: token::Client<'static>,
    owner: Address,
    worker: Address,
    reviewer: Address,
    stranger: Address,
    asset: Address,
}

fn setup() -> Fx {
    let env = Env::default();
    let admin = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(admin.clone());
    let asset = sac.address();
    let token = token::Client::new(&env, &asset);
    let owner = Address::generate(&env);
    let worker = Address::generate(&env);
    let reviewer = Address::generate(&env);
    let stranger = Address::generate(&env);
    env.mock_all_auths();
    token::StellarAssetClient::new(&env, &asset).mint(&owner, &1_000_000);
    let cid = env.register(AgentPact, ());
    let client = AgentPactClient::new(&env, &cid);
    Fx { env, client, token, owner, worker, reviewer, stranger, asset }
}

fn spec(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[7u8; 32])
}
fn evidence(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[9u8; 32])
}

fn funded_active(f: &Fx) -> u64 {
    let id = f.client.create(
        &f.owner, &f.worker, &f.reviewer, &f.asset,
        &vec![&f.env, 200i128, 500, 300], &spec(&f.env),
    );
    f.client.fund(&f.owner, &id);
    f.client.accept(&f.worker, &id);
    id
}

#[test]
fn full_lifecycle_and_accounting_invariant() {
    let f = setup();
    let owner_before = f.token.balance(&f.owner);
    let id = funded_active(&f);
    assert_eq!(f.client.get_accounting(&id), (1000, 0, 0, 1000));
    assert_eq!(f.token.balance(&f.owner), owner_before - 1000);

    for (i, amt) in [(0u32, 200i128), (1, 500), (2, 300)] {
        f.client.submit(&f.worker, &id, &i, &evidence(&f.env));
        let w_before = f.token.balance(&f.worker);
        f.client.approve(&f.reviewer, &id, &i);
        assert_eq!(f.token.balance(&f.worker), w_before + amt);
        let (funded, released, refunded, rem) = f.client.get_accounting(&id);
        assert_eq!(funded, released + refunded + rem);
        assert!(rem >= 0);
    }
    assert_eq!(f.client.get_accounting(&id), (1000, 1000, 0, 0));
    assert_eq!(f.client.get_agreement(&id).status, ST_COMPLETED);
    assert_eq!(f.token.balance(&f.worker), 1000);
}

#[test]
fn duplicate_payment_rejected() {
    let f = setup();
    let id = funded_active(&f);
    f.client.submit(&f.worker, &id, &0, &evidence(&f.env));
    f.client.approve(&f.reviewer, &id, &0);
    // Second approval of the same milestone must fail, balance unchanged.
    assert!(f.client.try_approve(&f.reviewer, &id, &0).is_err());
    assert_eq!(f.token.balance(&f.worker), 200);
}

#[test]
fn unauthorized_roles_rejected_by_contract_logic() {
    let f = setup();
    let id = f.client.create(
        &f.owner, &f.worker, &f.reviewer, &f.asset,
        &vec![&f.env, 100i128], &spec(&f.env),
    );
    // Stranger cannot fund someone else's agreement.
    assert!(f.client.try_fund(&f.stranger, &id).is_err());
    f.client.fund(&f.owner, &id);
    // Stranger cannot accept; designated worker can, exactly once.
    assert!(f.client.try_accept(&f.stranger, &id).is_err());
    f.client.accept(&f.worker, &id);
    assert!(f.client.try_accept(&f.worker, &id).is_err());
    // Owner/stranger cannot submit; worker cannot approve own work.
    assert!(f.client.try_submit(&f.owner, &id, &0, &evidence(&f.env)).is_err());
    f.client.submit(&f.worker, &id, &0, &evidence(&f.env));
    assert!(f.client.try_approve(&f.worker, &id, &0).is_err());
    assert!(f.client.try_approve(&f.stranger, &id, &0).is_err());
    f.client.approve(&f.reviewer, &id, &0);
    assert_eq!(f.token.balance(&f.worker), 100);
}

#[test]
fn no_auth_signature_no_create() {
    // Without any mocked authorization, require_auth must fail: this is a
    // real signature check, not mock_all_auths.
    let env = Env::default();
    let owner = Address::generate(&env);
    let worker = Address::generate(&env);
    let reviewer = Address::generate(&env);
    let asset = Address::generate(&env);
    let cid = env.register(AgentPact, ());
    let client = AgentPactClient::new(&env, &cid);
    let res = client.try_create(
        &owner, &worker, &reviewer, &asset,
        &vec![&env, 100i128], &spec(&env),
    );
    assert!(res.is_err());
}

#[test]
fn specific_mock_auth_create_only_for_owner() {
    // Authorize exactly one invocation by the owner; a stranger-signed
    // create under the same mock set must still fail.
    let env = Env::default();
    let owner = Address::generate(&env);
    let worker = Address::generate(&env);
    let reviewer = Address::generate(&env);
    let asset = Address::generate(&env);
    let stranger = Address::generate(&env);
    let cid = env.register(AgentPact, ());
    let client = AgentPactClient::new(&env, &cid);
    let amounts = vec![&env, 100i128];
    env.mock_auths(&[MockAuth {
        address: &owner,
        invoke: &MockAuthInvoke {
            contract: &cid,
            fn_name: "create",
            args: (owner.clone(), worker.clone(), reviewer.clone(), asset.clone(), amounts.clone(), spec(&env)).into_val(&env),
            sub_invokes: &[],
        },
    }]);
    let id = client.create(&owner, &worker, &reviewer, &asset, &amounts, &spec(&env));
    assert_eq!(id, 0);
    // Stranger has no authorized invocation.
    assert!(client.try_create(&stranger, &worker, &reviewer, &asset, &amounts, &spec(&env)).is_err());
}

#[test]
fn cancel_before_accept_refunds_exactly_once() {
    let f = setup();
    let id = f.client.create(
        &f.owner, &f.worker, &f.reviewer, &f.asset,
        &vec![&f.env, 400i128, 600], &spec(&f.env),
    );
    f.client.fund(&f.owner, &id);
    let before = f.token.balance(&f.owner);
    assert!(f.client.try_cancel(&f.stranger, &id).is_err());
    f.client.cancel(&f.owner, &id);
    assert_eq!(f.token.balance(&f.owner), before + 1000);
    assert_eq!(f.client.get_accounting(&id), (1000, 0, 1000, 0));
    assert!(f.client.try_cancel(&f.owner, &id).is_err());
}

#[test]
fn invalid_inputs_rejected() {
    let f = setup();
    assert!(f.client.try_create(&f.owner, &f.worker, &f.reviewer, &f.asset, &vec![&f.env], &spec(&f.env)).is_err());
    assert!(f.client.try_create(&f.owner, &f.worker, &f.reviewer, &f.asset, &vec![&f.env, 0i128], &spec(&f.env)).is_err());
    assert!(f.client.try_create(&f.owner, &f.worker, &f.reviewer, &f.asset, &vec![&f.env, -5i128], &spec(&f.env)).is_err());
    let many: Vec<i128> = vec![&f.env, 1,1,1,1,1,1,1,1,1,1,1];
    assert!(f.client.try_create(&f.owner, &f.worker, &f.reviewer, &f.asset, &many, &spec(&f.env)).is_err());
    assert!(f.client.try_get_agreement(&999).is_err());
}

#[test]
fn agreements_are_isolated() {
    let f = setup();
    let a = funded_active(&f);
    let b = funded_active(&f);
    assert_ne!(a, b);
    f.client.submit(&f.worker, &a, &0, &evidence(&f.env));
    f.client.approve(&f.reviewer, &a, &0);
    assert_eq!(f.client.get_accounting(&a), (1000, 200, 0, 800));
    assert_eq!(f.client.get_accounting(&b), (1000, 0, 0, 1000));
}
