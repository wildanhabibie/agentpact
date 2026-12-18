use super::*;
use soroban_sdk::testutils::{Address as _, Ledger as _, MockAuth, MockAuthInvoke};
use soroban_sdk::{vec, IntoVal};

struct Fx {
    env: Env,
    client: AgentPactClient<'static>,
    token: token::Client<'static>,
    cid: Address,
    owner: Address,
    worker: Address,
    reviewer: Address,
    resolver: Address,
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
    let resolver = Address::generate(&env);
    let stranger = Address::generate(&env);
    env.mock_all_auths();
    token::StellarAssetClient::new(&env, &asset).mint(&owner, &1_000_000);
    let cid = env.register(AgentPact, ());
    let client = AgentPactClient::new(&env, &cid);
    Fx { env, client, token, cid, owner, worker, reviewer, resolver, stranger, asset }
}

fn spec(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[7u8; 32])
}
fn evidence(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[9u8; 32])
}
fn evidence2(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[8u8; 32])
}

/// Accounting invariant, checked after individual transitions:
/// funded == released + refunded + remaining and remaining >= 0.
fn assert_invariant(f: &Fx, id: u64) {
    let (funded, released, refunded, rem) = f.client.get_accounting(&id);
    assert_eq!(funded, released + refunded + rem);
    assert!(rem >= 0);
}

fn create_default(f: &Fx, amounts: Vec<i128>) -> u64 {
    f.client.create(
        &f.owner, &f.worker, &f.reviewer, &f.asset,
        &amounts, &spec(&f.env), &f.resolver, &0u64,
    )
}

fn funded_active(f: &Fx) -> u64 {
    let id = create_default(f, vec![&f.env, 200i128, 500, 300]);
    f.client.fund(&f.owner, &id);
    f.client.accept(&f.worker, &id);
    id
}

/// Funded, accepted agreement with the given deadline. Caller sets the
/// ledger timestamp before creation so the deadline is in the future.
fn funded_active_deadline(f: &Fx, amounts: Vec<i128>, deadline: u64) -> u64 {
    let id = f.client.create(
        &f.owner, &f.worker, &f.reviewer, &f.asset,
        &amounts, &spec(&f.env), &f.resolver, &deadline,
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
    assert_invariant(&f, id);

    for (i, amt) in [(0u32, 200i128), (1, 500), (2, 300)] {
        f.client.submit(&f.worker, &id, &i, &evidence(&f.env));
        assert_invariant(&f, id);
        let w_before = f.token.balance(&f.worker);
        f.client.approve(&f.reviewer, &id, &i);
        assert_eq!(f.token.balance(&f.worker), w_before + amt);
        assert_invariant(&f, id);
    }
    assert_eq!(f.client.get_accounting(&id), (1000, 1000, 0, 0));
    assert_eq!(f.client.get_agreement(&id).status, ST_COMPLETED);
    assert_eq!(f.token.balance(&f.worker), 1000);
    assert_eq!(f.token.balance(&f.cid), 0);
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
    assert_invariant(&f, id);
}

#[test]
fn unauthorized_roles_rejected_by_contract_logic() {
    let f = setup();
    let id = create_default(&f, vec![&f.env, 100i128]);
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
    assert_invariant(&f, id);
}

#[test]
fn no_auth_signature_no_create() {
    // Without any mocked authorization, require_auth must fail: this is a
    // real signature check, not mock_all_auths.
    let env = Env::default();
    let owner = Address::generate(&env);
    let worker = Address::generate(&env);
    let reviewer = Address::generate(&env);
    let resolver = Address::generate(&env);
    let asset = Address::generate(&env);
    let cid = env.register(AgentPact, ());
    let client = AgentPactClient::new(&env, &cid);
    let res = client.try_create(
        &owner, &worker, &reviewer, &asset,
        &vec![&env, 100i128], &spec(&env), &resolver, &0u64,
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
    let resolver = Address::generate(&env);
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
            args: (owner.clone(), worker.clone(), reviewer.clone(), asset.clone(), amounts.clone(), spec(&env), resolver.clone(), 0u64).into_val(&env),
            sub_invokes: &[],
        },
    }]);
    let id = client.create(&owner, &worker, &reviewer, &asset, &amounts, &spec(&env), &resolver, &0u64);
    assert_eq!(id, 0);
    // Stranger has no authorized invocation.
    assert!(client.try_create(&stranger, &worker, &reviewer, &asset, &amounts, &spec(&env), &resolver, &0u64).is_err());
}

#[test]
fn cancel_before_accept_refunds_exactly_once() {
    let f = setup();
    let id = create_default(&f, vec![&f.env, 400i128, 600]);
    f.client.fund(&f.owner, &id);
    let before = f.token.balance(&f.owner);
    assert!(f.client.try_cancel(&f.stranger, &id).is_err());
    f.client.cancel(&f.owner, &id);
    assert_eq!(f.token.balance(&f.owner), before + 1000);
    assert_eq!(f.client.get_accounting(&id), (1000, 0, 1000, 0));
    assert_invariant(&f, id);
    assert!(f.client.try_cancel(&f.owner, &id).is_err());
}

#[test]
fn invalid_inputs_rejected() {
    let f = setup();
    assert!(f.client.try_create(&f.owner, &f.worker, &f.reviewer, &f.asset, &vec![&f.env], &spec(&f.env), &f.resolver, &0u64).is_err());
    assert!(f.client.try_create(&f.owner, &f.worker, &f.reviewer, &f.asset, &vec![&f.env, 0i128], &spec(&f.env), &f.resolver, &0u64).is_err());
    assert!(f.client.try_create(&f.owner, &f.worker, &f.reviewer, &f.asset, &vec![&f.env, -5i128], &spec(&f.env), &f.resolver, &0u64).is_err());
    let many: Vec<i128> = vec![&f.env, 1,1,1,1,1,1,1,1,1,1,1];
    assert!(f.client.try_create(&f.owner, &f.worker, &f.reviewer, &f.asset, &many, &spec(&f.env), &f.resolver, &0u64).is_err());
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
    assert_invariant(&f, a);
    assert_invariant(&f, b);
}

#[test]
fn revision_flow_clears_evidence_and_allows_resubmit() {
    let f = setup();
    let id = funded_active(&f);
    // Cannot request revision on a milestone that was never submitted.
    assert!(f.client.try_request_revision(&f.reviewer, &id, &0).is_err());
    f.client.submit(&f.worker, &id, &0, &evidence(&f.env));
    assert_invariant(&f, id);
    // Only the reviewer may request a revision.
    assert!(f.client.try_request_revision(&f.owner, &id, &0).is_err());
    assert!(f.client.try_request_revision(&f.worker, &id, &0).is_err());
    assert!(f.client.try_request_revision(&f.resolver, &id, &0).is_err());
    assert!(f.client.try_request_revision(&f.stranger, &id, &0).is_err());

    f.client.request_revision(&f.reviewer, &id, &0);
    let a = f.client.get_agreement(&id);
    assert_eq!(a.status, ST_ACTIVE);
    assert_eq!(a.milestones.get(0).unwrap().status, MS_REVISION_REQUESTED);
    // Evidence is cleared: nothing stale remains to approve.
    assert_eq!(a.milestones.get(0).unwrap().evidence, None);
    assert_invariant(&f, id);

    // Approve from REVISION_REQUESTED must fail; a second revision
    // request on a non-submitted milestone must fail too.
    assert!(f.client.try_approve(&f.reviewer, &id, &0).is_err());
    assert!(f.client.try_request_revision(&f.reviewer, &id, &0).is_err());
    assert_eq!(f.token.balance(&f.worker), 0);

    // Worker resubmits fresh evidence and gets paid exactly once.
    f.client.submit(&f.worker, &id, &0, &evidence2(&f.env));
    let a = f.client.get_agreement(&id);
    assert_eq!(a.milestones.get(0).unwrap().status, MS_SUBMITTED);
    assert_eq!(a.milestones.get(0).unwrap().evidence, Some(evidence2(&f.env)));
    assert_invariant(&f, id);
    f.client.approve(&f.reviewer, &id, &0);
    assert_eq!(f.token.balance(&f.worker), 200);
    assert_eq!(f.client.get_accounting(&id), (1000, 200, 0, 800));
    assert_invariant(&f, id);
    // No revision after release.
    assert!(f.client.try_request_revision(&f.reviewer, &id, &0).is_err());
}

#[test]
fn deadline_enforced_on_create_and_submit() {
    let f = setup();
    f.env.ledger().set_timestamp(1000);
    // Past deadline, and deadline == now (not strictly future), rejected.
    assert_eq!(
        f.client.try_create(&f.owner, &f.worker, &f.reviewer, &f.asset,
            &vec![&f.env, 100i128], &spec(&f.env), &f.resolver, &999u64),
        Err(Ok(Error::DeadlineExpired))
    );
    assert_eq!(
        f.client.try_create(&f.owner, &f.worker, &f.reviewer, &f.asset,
            &vec![&f.env, 100i128], &spec(&f.env), &f.resolver, &1000u64),
        Err(Ok(Error::DeadlineExpired))
    );

    let id = f.client.create(
        &f.owner, &f.worker, &f.reviewer, &f.asset,
        &vec![&f.env, 100i128, 100], &spec(&f.env), &f.resolver, &2000u64,
    );
    assert_eq!(f.client.get_agreement(&id).deadline, 2000);
    f.client.fund(&f.owner, &id);
    f.client.accept(&f.worker, &id);

    // Submission exactly at the deadline is allowed.
    f.env.ledger().set_timestamp(2000);
    f.client.submit(&f.worker, &id, &0, &evidence(&f.env));
    assert_invariant(&f, id);

    // Submission after the deadline is rejected with DeadlineExpired.
    f.env.ledger().set_timestamp(2001);
    assert_eq!(
        f.client.try_submit(&f.worker, &id, &1, &evidence(&f.env)),
        Err(Ok(Error::DeadlineExpired))
    );
    assert_eq!(f.client.get_agreement(&id).milestones.get(1).unwrap().status, MS_PENDING);
    assert_invariant(&f, id);

    // The deadline gates submission only: work submitted in time can
    // still be approved (and paid) after it.
    f.client.approve(&f.reviewer, &id, &0);
    assert_eq!(f.token.balance(&f.worker), 100);
    assert_eq!(f.client.get_accounting(&id), (200, 100, 0, 100));
    assert_invariant(&f, id);
}

#[test]
fn deadline_zero_means_no_deadline() {
    let f = setup();
    f.env.ledger().set_timestamp(1_000_000);
    let id = create_default(&f, vec![&f.env, 100i128]);
    assert_eq!(f.client.get_agreement(&id).deadline, 0);
    f.client.fund(&f.owner, &id);
    f.client.accept(&f.worker, &id);
    f.env.ledger().set_timestamp(2_000_000_000);
    f.client.submit(&f.worker, &id, &0, &evidence(&f.env));
    f.client.approve(&f.reviewer, &id, &0);
    assert_eq!(f.client.get_agreement(&id).status, ST_COMPLETED);
    assert_invariant(&f, id);
}

#[test]
fn dispute_release_returns_to_active_then_completes() {
    let f = setup();
    let id = funded_active(&f);
    f.client.submit(&f.worker, &id, &0, &evidence(&f.env));
    assert_invariant(&f, id);

    // Strangers and the resolver cannot raise; a pending milestone
    // cannot be disputed.
    assert!(f.client.try_raise_dispute(&f.stranger, &id, &0).is_err());
    assert!(f.client.try_raise_dispute(&f.resolver, &id, &0).is_err());
    assert!(f.client.try_raise_dispute(&f.owner, &id, &1).is_err());

    f.client.raise_dispute(&f.worker, &id, &0);
    let a = f.client.get_agreement(&id);
    assert_eq!(a.status, ST_DISPUTED);
    assert_eq!(a.milestones.get(0).unwrap().status, MS_DISPUTED);
    // Evidence is retained for the resolver.
    assert_eq!(a.milestones.get(0).unwrap().evidence, Some(evidence(&f.env)));
    assert_invariant(&f, id);

    // While disputed, every other transition is blocked.
    assert!(f.client.try_approve(&f.reviewer, &id, &0).is_err());
    assert!(f.client.try_submit(&f.worker, &id, &1, &evidence(&f.env)).is_err());
    assert!(f.client.try_request_revision(&f.reviewer, &id, &0).is_err());
    assert!(f.client.try_raise_dispute(&f.owner, &id, &0).is_err());
    assert!(f.client.try_cancel(&f.owner, &id).is_err());
    assert_invariant(&f, id);

    // Only the resolver may resolve, and only the disputed milestone.
    assert!(f.client.try_resolve_dispute(&f.stranger, &id, &0, &true).is_err());
    assert!(f.client.try_resolve_dispute(&f.owner, &id, &0, &false).is_err());
    assert!(f.client.try_resolve_dispute(&f.worker, &id, &0, &true).is_err());
    assert!(f.client.try_resolve_dispute(&f.reviewer, &id, &0, &true).is_err());
    assert!(f.client.try_resolve_dispute(&f.resolver, &id, &1, &true).is_err());
    assert!(f.client.try_resolve_dispute(&f.resolver, &id, &2, &false).is_err());
    assert_eq!(f.token.balance(&f.worker), 0);
    assert_invariant(&f, id);

    // Release exactly the disputed milestone's amount to the worker.
    f.client.resolve_dispute(&f.resolver, &id, &0, &true);
    assert_eq!(f.token.balance(&f.worker), 200);
    let a = f.client.get_agreement(&id);
    assert_eq!(a.status, ST_ACTIVE);
    assert_eq!(a.milestones.get(0).unwrap().status, MS_RELEASED);
    assert_eq!(f.client.get_accounting(&id), (1000, 200, 0, 800));
    assert_invariant(&f, id);

    // Double resolve must fail, in either direction.
    assert!(f.client.try_resolve_dispute(&f.resolver, &id, &0, &true).is_err());
    assert!(f.client.try_resolve_dispute(&f.resolver, &id, &0, &false).is_err());
    assert_eq!(f.token.balance(&f.worker), 200);
    assert_invariant(&f, id);

    // Remaining milestones proceed normally to completion.
    for i in [1u32, 2] {
        f.client.submit(&f.worker, &id, &i, &evidence(&f.env));
        f.client.approve(&f.reviewer, &id, &i);
        assert_invariant(&f, id);
    }
    assert_eq!(f.client.get_agreement(&id).status, ST_COMPLETED);
    assert_eq!(f.client.get_accounting(&id), (1000, 1000, 0, 0));
    assert_eq!(f.token.balance(&f.cid), 0);
}

#[test]
fn dispute_refund_mixed_settlement_ends_settled_not_locked() {
    let f = setup();
    let id = funded_active(&f);
    // Milestone 0 released normally.
    f.client.submit(&f.worker, &id, &0, &evidence(&f.env));
    f.client.approve(&f.reviewer, &id, &0);
    assert_invariant(&f, id);
    // Milestone 1 disputed by the reviewer, refunded by the resolver.
    f.client.submit(&f.worker, &id, &1, &evidence(&f.env));
    f.client.raise_dispute(&f.reviewer, &id, &1);
    assert_eq!(f.client.get_agreement(&id).status, ST_DISPUTED);
    assert_invariant(&f, id);
    let owner_before = f.token.balance(&f.owner);
    f.client.resolve_dispute(&f.resolver, &id, &1, &false);
    assert_eq!(f.token.balance(&f.owner), owner_before + 500);
    let a = f.client.get_agreement(&id);
    assert_eq!(a.status, ST_ACTIVE);
    assert_eq!(a.milestones.get(1).unwrap().status, MS_REFUNDED);
    assert_eq!(f.client.get_accounting(&id), (1000, 200, 500, 300));
    assert_invariant(&f, id);
    // Double resolve must fail.
    assert!(f.client.try_resolve_dispute(&f.resolver, &id, &1, &false).is_err());
    assert!(f.client.try_resolve_dispute(&f.resolver, &id, &1, &true).is_err());

    // Final milestone approved: all settled with a refund, so the
    // terminal state is SETTLED (not COMPLETED, not stuck ACTIVE),
    // remaining is 0 and no escrow is locked.
    f.client.submit(&f.worker, &id, &2, &evidence(&f.env));
    f.client.approve(&f.reviewer, &id, &2);
    assert_eq!(f.client.get_agreement(&id).status, ST_SETTLED);
    assert_eq!(f.client.get_accounting(&id), (1000, 500, 500, 0));
    assert_eq!(f.token.balance(&f.worker), 500);
    assert_eq!(f.token.balance(&f.cid), 0);
    assert_invariant(&f, id);
}

#[test]
fn dispute_refund_of_only_milestone_is_terminal() {
    let f = setup();
    let owner_start = f.token.balance(&f.owner);
    let id = create_default(&f, vec![&f.env, 400i128]);
    f.client.fund(&f.owner, &id);
    f.client.accept(&f.worker, &id);
    f.client.submit(&f.worker, &id, &0, &evidence(&f.env));
    f.client.raise_dispute(&f.owner, &id, &0);
    assert_invariant(&f, id);
    f.client.resolve_dispute(&f.resolver, &id, &0, &false);
    // Fully refunded: terminal SETTLED, owner made whole, nothing locked.
    assert_eq!(f.client.get_agreement(&id).status, ST_SETTLED);
    assert_eq!(f.client.get_accounting(&id), (400, 0, 400, 0));
    assert_eq!(f.token.balance(&f.owner), owner_start);
    assert_eq!(f.token.balance(&f.worker), 0);
    assert_eq!(f.token.balance(&f.cid), 0);
    assert_invariant(&f, id);
    // Terminal: no double resolve, no resubmit, no new dispute.
    assert!(f.client.try_resolve_dispute(&f.resolver, &id, &0, &false).is_err());
    assert!(f.client.try_submit(&f.worker, &id, &0, &evidence(&f.env)).is_err());
    assert!(f.client.try_raise_dispute(&f.owner, &id, &0).is_err());
}

#[test]
fn dispute_release_of_only_milestone_completes() {
    let f = setup();
    let id = create_default(&f, vec![&f.env, 400i128]);
    f.client.fund(&f.owner, &id);
    // Cannot dispute before acceptance (agreement not ACTIVE).
    assert!(f.client.try_raise_dispute(&f.owner, &id, &0).is_err());
    f.client.accept(&f.worker, &id);
    f.client.submit(&f.worker, &id, &0, &evidence(&f.env));
    f.client.raise_dispute(&f.owner, &id, &0);
    assert_invariant(&f, id);
    f.client.resolve_dispute(&f.resolver, &id, &0, &true);
    // Fully released via dispute: COMPLETED, exactly like approval.
    assert_eq!(f.client.get_agreement(&id).status, ST_COMPLETED);
    assert_eq!(f.client.get_accounting(&id), (400, 400, 0, 0));
    assert_eq!(f.token.balance(&f.worker), 400);
    assert_eq!(f.token.balance(&f.cid), 0);
    assert_invariant(&f, id);
    assert!(f.client.try_resolve_dispute(&f.resolver, &id, &0, &true).is_err());
}

#[test]
fn claim_expired_refunds_pending_and_revision_requested_to_settled() {
    let f = setup();
    let owner_start = f.token.balance(&f.owner);
    f.env.ledger().set_timestamp(1000);
    let id = funded_active_deadline(&f, vec![&f.env, 200i128, 500, 300], 2000);
    // Milestone 0 released normally; milestone 1 sent back for revision
    // (REVISION_REQUESTED); milestone 2 never submitted (PENDING).
    f.client.submit(&f.worker, &id, &0, &evidence(&f.env));
    f.client.approve(&f.reviewer, &id, &0);
    f.client.submit(&f.worker, &id, &1, &evidence(&f.env));
    f.client.request_revision(&f.reviewer, &id, &1);
    assert_eq!(f.client.get_accounting(&id), (1000, 200, 0, 800));
    assert_invariant(&f, id);

    // Before the deadline, and exactly at it, nothing is claimable yet:
    // expiry requires ledger timestamp > deadline.
    assert!(f.client.try_claim_expired(&f.owner, &id, &1).is_err());
    assert!(f.client.try_claim_expired(&f.owner, &id, &2).is_err());
    f.env.ledger().set_timestamp(2000);
    assert!(f.client.try_claim_expired(&f.owner, &id, &1).is_err());
    assert!(f.client.try_claim_expired(&f.owner, &id, &2).is_err());
    assert_eq!(f.client.get_accounting(&id), (1000, 200, 0, 800));
    assert_invariant(&f, id);

    // After the deadline neither milestone can be (re)submitted, and
    // only the owner may claim: worker, reviewer, resolver, and
    // strangers are all rejected with balances unchanged.
    f.env.ledger().set_timestamp(2001);
    assert_eq!(
        f.client.try_submit(&f.worker, &id, &2, &evidence(&f.env)),
        Err(Ok(Error::DeadlineExpired))
    );
    let owner_before = f.token.balance(&f.owner);
    assert!(f.client.try_claim_expired(&f.worker, &id, &2).is_err());
    assert!(f.client.try_claim_expired(&f.reviewer, &id, &2).is_err());
    assert!(f.client.try_claim_expired(&f.resolver, &id, &2).is_err());
    assert!(f.client.try_claim_expired(&f.stranger, &id, &2).is_err());
    assert_eq!(f.token.balance(&f.owner), owner_before);
    assert_invariant(&f, id);

    // Owner claims the PENDING milestone: exactly its amount back, the
    // agreement stays ACTIVE while milestone 1 is still unsettled.
    f.client.claim_expired(&f.owner, &id, &2);
    assert_eq!(f.token.balance(&f.owner), owner_before + 300);
    let a = f.client.get_agreement(&id);
    assert_eq!(a.status, ST_ACTIVE);
    assert_eq!(a.milestones.get(2).unwrap().status, MS_REFUNDED);
    assert_eq!(f.client.get_accounting(&id), (1000, 200, 300, 500));
    assert_invariant(&f, id);

    // Double claim of the same milestone fails, balance unchanged.
    assert!(f.client.try_claim_expired(&f.owner, &id, &2).is_err());
    assert_eq!(f.token.balance(&f.owner), owner_before + 300);
    assert_invariant(&f, id);

    // Owner claims the REVISION_REQUESTED milestone: every milestone is
    // now settled with refunds, so the agreement is terminal SETTLED,
    // remaining is 0, and no escrow is locked.
    f.client.claim_expired(&f.owner, &id, &1);
    assert_eq!(f.token.balance(&f.owner), owner_before + 800);
    assert_eq!(f.token.balance(&f.owner), owner_start - 200);
    let a = f.client.get_agreement(&id);
    assert_eq!(a.status, ST_SETTLED);
    assert_eq!(a.milestones.get(1).unwrap().status, MS_REFUNDED);
    assert_eq!(f.client.get_accounting(&id), (1000, 200, 800, 0));
    assert_eq!(f.token.balance(&f.worker), 200);
    assert_eq!(f.token.balance(&f.cid), 0);
    assert_invariant(&f, id);

    // Terminal: no further claim, submit, or dispute is possible.
    assert!(f.client.try_claim_expired(&f.owner, &id, &1).is_err());
    assert!(f.client.try_submit(&f.worker, &id, &1, &evidence(&f.env)).is_err());
    assert!(f.client.try_raise_dispute(&f.owner, &id, &1).is_err());
    assert_invariant(&f, id);
}

#[test]
fn claim_expired_rejected_for_submitted_released_and_refunded() {
    let f = setup();
    f.env.ledger().set_timestamp(1000);
    let id = funded_active_deadline(&f, vec![&f.env, 100i128, 100, 100], 2000);
    // Milestone 0 submitted in time; 1 and 2 stay PENDING.
    f.client.submit(&f.worker, &id, &0, &evidence(&f.env));
    assert_invariant(&f, id);

    f.env.ledger().set_timestamp(2001);
    // SUBMITTED work is not claimable after the deadline: it keeps its
    // approve path and pays the worker exactly once.
    assert!(f.client.try_claim_expired(&f.owner, &id, &0).is_err());
    assert_eq!(f.client.get_agreement(&id).milestones.get(0).unwrap().status, MS_SUBMITTED);
    assert_invariant(&f, id);
    f.client.approve(&f.reviewer, &id, &0);
    assert_eq!(f.token.balance(&f.worker), 100);
    assert_invariant(&f, id);

    // RELEASED milestone cannot be claimed while the agreement is
    // still ACTIVE (milestones 1 and 2 unsettled).
    assert_eq!(f.client.get_agreement(&id).status, ST_ACTIVE);
    assert!(f.client.try_claim_expired(&f.owner, &id, &0).is_err());
    assert_eq!(f.client.get_accounting(&id), (300, 100, 0, 200));
    assert_invariant(&f, id);

    // Claim milestone 1, then a second claim on the now-REFUNDED
    // milestone fails while the agreement is still ACTIVE.
    let owner_before = f.token.balance(&f.owner);
    f.client.claim_expired(&f.owner, &id, &1);
    assert_eq!(f.token.balance(&f.owner), owner_before + 100);
    assert_eq!(f.client.get_agreement(&id).status, ST_ACTIVE);
    assert!(f.client.try_claim_expired(&f.owner, &id, &1).is_err());
    assert_eq!(f.token.balance(&f.owner), owner_before + 100);
    assert_eq!(f.client.get_accounting(&id), (300, 100, 100, 100));
    assert_invariant(&f, id);

    // Claiming the last PENDING milestone settles the agreement.
    f.client.claim_expired(&f.owner, &id, &2);
    assert_eq!(f.client.get_agreement(&id).status, ST_SETTLED);
    assert_eq!(f.client.get_accounting(&id), (300, 100, 200, 0));
    assert_eq!(f.token.balance(&f.cid), 0);
    assert_invariant(&f, id);
}

#[test]
fn claim_expired_rejected_without_deadline_or_before_acceptance() {
    let f = setup();
    // Deadline 0 means no deadline: never claimable, however late.
    let id = funded_active(&f);
    f.env.ledger().set_timestamp(2_000_000_000);
    assert!(f.client.try_claim_expired(&f.owner, &id, &0).is_err());
    assert_eq!(f.client.get_accounting(&id), (1000, 0, 0, 1000));
    assert_invariant(&f, id);

    // A deadline agreement that was never accepted is not ACTIVE, so
    // claim_expired is rejected even after the deadline; the pre-accept
    // exit remains cancel, which refunds the whole escrow.
    f.env.ledger().set_timestamp(1000);
    let id2 = f.client.create(
        &f.owner, &f.worker, &f.reviewer, &f.asset,
        &vec![&f.env, 400i128], &spec(&f.env), &f.resolver, &2000u64,
    );
    f.env.ledger().set_timestamp(2001);
    assert!(f.client.try_claim_expired(&f.owner, &id2, &0).is_err());
    f.client.fund(&f.owner, &id2);
    assert_invariant(&f, id2);
    assert!(f.client.try_claim_expired(&f.owner, &id2, &0).is_err());
    let owner_before = f.token.balance(&f.owner);
    f.client.cancel(&f.owner, &id2);
    assert_eq!(f.token.balance(&f.owner), owner_before + 400);
    assert_eq!(f.client.get_agreement(&id2).status, ST_CANCELLED);
    assert_eq!(f.client.get_accounting(&id2), (400, 0, 400, 0));
    assert_invariant(&f, id2);
}

#[test]
fn claim_expired_blocked_while_disputed_then_settles() {
    let f = setup();
    let owner_start = f.token.balance(&f.owner);
    f.env.ledger().set_timestamp(1000);
    let id = funded_active_deadline(&f, vec![&f.env, 100i128, 100], 2000);
    // Milestone 0 disputed; milestone 1 stays PENDING.
    f.client.submit(&f.worker, &id, &0, &evidence(&f.env));
    f.client.raise_dispute(&f.owner, &id, &0);
    assert_eq!(f.client.get_agreement(&id).status, ST_DISPUTED);
    assert_invariant(&f, id);

    // After the deadline, while DISPUTED nothing is claimable: not the
    // DISPUTED milestone itself, and not the expired PENDING one either
    // (agreement must be ACTIVE). Resolution comes first.
    f.env.ledger().set_timestamp(2001);
    assert!(f.client.try_claim_expired(&f.owner, &id, &0).is_err());
    assert!(f.client.try_claim_expired(&f.owner, &id, &1).is_err());
    assert_eq!(f.client.get_accounting(&id), (200, 0, 0, 200));
    assert_invariant(&f, id);

    // Resolver refunds the disputed milestone, lifting the agreement
    // back to ACTIVE; now the expired PENDING milestone is claimable.
    f.client.resolve_dispute(&f.resolver, &id, &0, &false);
    assert_eq!(f.client.get_agreement(&id).status, ST_ACTIVE);
    assert_eq!(f.client.get_accounting(&id), (200, 0, 100, 100));
    assert_invariant(&f, id);

    f.client.claim_expired(&f.owner, &id, &1);
    assert_eq!(f.client.get_agreement(&id).status, ST_SETTLED);
    assert_eq!(f.client.get_accounting(&id), (200, 0, 200, 0));
    assert_eq!(f.token.balance(&f.owner), owner_start);
    assert_eq!(f.token.balance(&f.worker), 0);
    assert_eq!(f.token.balance(&f.cid), 0);
    assert_invariant(&f, id);
    // Terminal: double claim fails.
    assert!(f.client.try_claim_expired(&f.owner, &id, &1).is_err());
}
