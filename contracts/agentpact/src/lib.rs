#![no_std]
//! AGENTPACT — programmable milestone escrow for human and AI-agent work.
//! Testnet prototype. The contract is the authoritative ledger: agreement
//! state, escrow accounting, and every authorized transition live here.
//!
//! Lifecycle: create -> fund -> accept -> (submit -> approve |
//! request_revision -> submit again | raise_dispute -> resolve_dispute)*
//! -> COMPLETED / SETTLED. Cancel is only possible before acceptance.
//!
//! Deadline: `deadline` is a Unix timestamp (ledger time), 0 = no deadline.
//! It gates submission: a milestone submitted at or before the deadline
//! may still be approved, sent back for revision, disputed, and resolved
//! after it. A submission (including a resubmission after a revision
//! request) after the deadline is rejected with `Error::DeadlineExpired`.
//! A milestone still PENDING or REVISION_REQUESTED after the deadline can
//! never be submitted, so the owner may reclaim exactly its amount via
//! `claim_expired`; no escrow stays locked behind an expired deadline.
//!
//! Disputes: while an agreement is DISPUTED every other transition is
//! blocked. The resolver can settle exactly the disputed milestone, for
//! exactly its amount, either released to the worker or refunded to the
//! owner — no other milestone and no other amount is reachable.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, token, Address, BytesN,
    Env, Vec,
};

pub const MAX_MILESTONES: u32 = 10;

// Agreement status
pub const ST_CREATED: u32 = 0;
pub const ST_FUNDED: u32 = 1;
pub const ST_ACTIVE: u32 = 2;
/// Terminal: every milestone released to the worker, nothing refunded.
pub const ST_COMPLETED: u32 = 3;
/// Terminal: cancelled before worker acceptance, escrow refunded.
pub const ST_CANCELLED: u32 = 4;
/// A milestone is under dispute; only `resolve_dispute` may proceed.
pub const ST_DISPUTED: u32 = 5;
/// Terminal: every milestone settled (released and/or refunded) with at
/// least one refund, so the agreement did not complete in full. Remaining
/// escrow is 0; no funds are locked.
pub const ST_SETTLED: u32 = 6;

// Milestone status
pub const MS_PENDING: u32 = 0;
pub const MS_SUBMITTED: u32 = 1;
pub const MS_RELEASED: u32 = 2;
pub const MS_REFUNDED: u32 = 3;
/// Reviewer sent the submission back; evidence is cleared and the worker
/// may submit again. Approval from this state is rejected.
pub const MS_REVISION_REQUESTED: u32 = 4;
/// Under dispute; evidence is retained for the resolver. Only the
/// resolver may settle this milestone.
pub const MS_DISPUTED: u32 = 5;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    NotFound = 1,
    InvalidState = 2,
    InvalidAmount = 3,
    InvalidMilestones = 4,
    AlreadySettled = 5,
    AccountingMismatch = 6,
    /// Submission attempted after the agreement deadline, or an agreement
    /// was created with a non-zero deadline that is not in the future.
    DeadlineExpired = 7,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Milestone {
    pub amount: i128,
    pub status: u32,
    pub evidence: Option<BytesN<32>>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Agreement {
    pub owner: Address,
    pub worker: Address,
    pub reviewer: Address,
    pub asset: Address,
    pub spec_hash: BytesN<32>,
    pub total: i128,
    pub funded: i128,
    pub released: i128,
    pub refunded: i128,
    pub status: u32,
    pub milestones: Vec<Milestone>,
    /// Bounded dispute resolver: may settle only a disputed milestone,
    /// only for its exact amount, to the worker or back to the owner.
    pub resolver: Address,
    /// Submission deadline as a Unix timestamp (ledger time).
    /// 0 = no deadline. Submission at `timestamp == deadline` is allowed;
    /// submission after it is rejected with `Error::DeadlineExpired`.
    pub deadline: u64,
}

#[contracttype]
pub enum DataKey {
    NextId,
    Agreement(u64),
}

fn load(env: &Env, id: u64) -> Result<Agreement, Error> {
    env.storage()
        .persistent()
        .get(&DataKey::Agreement(id))
        .ok_or(Error::NotFound)
}

fn save(env: &Env, id: u64, a: &Agreement) {
    env.storage().persistent().set(&DataKey::Agreement(id), a);
    // Keep funded agreements recoverable: extend TTL on every write.
    env.storage()
        .persistent()
        .extend_ttl(&DataKey::Agreement(id), 100_000, 500_000);
}

fn remaining(a: &Agreement) -> i128 {
    a.funded - a.released - a.refunded
}

/// Recompute the agreement status after a milestone settles (approve or
/// dispute resolution). Every milestone amount is positive and
/// `funded == total == sum(amounts)`, so `remaining == 0` exactly when
/// all milestones are settled. In that case the agreement is terminal:
/// COMPLETED if nothing was refunded, SETTLED otherwise — never left
/// ACTIVE with no payable milestone and no exit. Otherwise it is ACTIVE
/// (this also lifts a DISPUTED agreement back to ACTIVE once its disputed
/// milestone is settled and others remain).
fn refresh_status_after_settle(a: &mut Agreement) {
    let all_settled = a
        .milestones
        .iter()
        .all(|m| m.status == MS_RELEASED || m.status == MS_REFUNDED);
    if all_settled {
        a.status = if a.refunded == 0 {
            ST_COMPLETED
        } else {
            ST_SETTLED
        };
    } else {
        a.status = ST_ACTIVE;
    }
}

#[contract]
pub struct AgentPact;

#[contractimpl]
impl AgentPact {
    /// Create an unfunded agreement. Only the owner may create their own.
    ///
    /// `resolver` is the bounded dispute resolver (see `resolve_dispute`).
    /// `deadline` is a Unix timestamp; 0 means no deadline. A non-zero
    /// deadline must be strictly in the future at creation time,
    /// otherwise `Error::DeadlineExpired` is returned.
    pub fn create(
        env: Env,
        owner: Address,
        worker: Address,
        reviewer: Address,
        asset: Address,
        amounts: Vec<i128>,
        spec_hash: BytesN<32>,
        resolver: Address,
        deadline: u64,
    ) -> Result<u64, Error> {
        owner.require_auth();
        if deadline != 0 && deadline <= env.ledger().timestamp() {
            return Err(Error::DeadlineExpired);
        }
        let n = amounts.len();
        if n == 0 || n > MAX_MILESTONES {
            return Err(Error::InvalidMilestones);
        }
        let mut total: i128 = 0;
        let mut milestones = Vec::new(&env);
        for amount in amounts.iter() {
            if amount <= 0 {
                return Err(Error::InvalidAmount);
            }
            total = total.checked_add(amount).ok_or(Error::InvalidAmount)?;
            milestones.push_back(Milestone {
                amount,
                status: MS_PENDING,
                evidence: None,
            });
        }
        let id: u64 = env.storage().instance().get(&DataKey::NextId).unwrap_or(0);
        env.storage().instance().set(&DataKey::NextId, &(id + 1));
        let a = Agreement {
            owner,
            worker,
            reviewer,
            asset,
            spec_hash,
            total,
            funded: 0,
            released: 0,
            refunded: 0,
            status: ST_CREATED,
            milestones,
            resolver,
            deadline,
        };
        save(&env, id, &a);
        env.events()
            .publish((symbol_short!("created"), id), total);
        Ok(id)
    }

    /// Fund escrow with the exact agreement total in the configured asset.
    pub fn fund(env: Env, owner: Address, id: u64) -> Result<(), Error> {
        owner.require_auth();
        let mut a = load(&env, id)?;
        if a.owner != owner {
            return Err(Error::InvalidState);
        }
        if a.status != ST_CREATED {
            return Err(Error::InvalidState);
        }
        let client = token::Client::new(&env, &a.asset);
        client.transfer(&owner, &env.current_contract_address(), &a.total);
        a.funded = a.total;
        a.status = ST_FUNDED;
        save(&env, id, &a);
        env.events().publish((symbol_short!("funded"), id), a.total);
        Ok(())
    }

    /// Only the designated worker may accept a funded agreement, once.
    pub fn accept(env: Env, worker: Address, id: u64) -> Result<(), Error> {
        worker.require_auth();
        let mut a = load(&env, id)?;
        if a.worker != worker || a.status != ST_FUNDED {
            return Err(Error::InvalidState);
        }
        a.status = ST_ACTIVE;
        save(&env, id, &a);
        env.events().publish((symbol_short!("accepted"), id), ());
        Ok(())
    }

    /// Worker submits a deliverable commitment (digest of the artifact).
    /// Allowed from PENDING, and again from REVISION_REQUESTED after the
    /// reviewer sent the previous submission back. If the agreement has a
    /// deadline, submission after it (ledger timestamp > deadline) is
    /// rejected with `Error::DeadlineExpired`; submission exactly at the
    /// deadline is allowed.
    pub fn submit(
        env: Env,
        worker: Address,
        id: u64,
        milestone: u32,
        evidence: BytesN<32>,
    ) -> Result<(), Error> {
        worker.require_auth();
        let mut a = load(&env, id)?;
        if a.worker != worker || a.status != ST_ACTIVE {
            return Err(Error::InvalidState);
        }
        if a.deadline != 0 && env.ledger().timestamp() > a.deadline {
            return Err(Error::DeadlineExpired);
        }
        let mut m = a
            .milestones
            .get(milestone)
            .ok_or(Error::InvalidMilestones)?;
        if m.status != MS_PENDING && m.status != MS_REVISION_REQUESTED {
            return Err(Error::InvalidState);
        }
        m.status = MS_SUBMITTED;
        m.evidence = Some(evidence);
        a.milestones.set(milestone, m);
        save(&env, id, &a);
        env.events()
            .publish((symbol_short!("submitted"), id, milestone), ());
        Ok(())
    }

    /// Reviewer sends a submitted milestone back for revision. The
    /// milestone moves to REVISION_REQUESTED and its evidence is cleared,
    /// so nothing stale can be approved; the worker must submit fresh
    /// evidence. No funds move.
    pub fn request_revision(
        env: Env,
        reviewer: Address,
        id: u64,
        milestone: u32,
    ) -> Result<(), Error> {
        reviewer.require_auth();
        let mut a = load(&env, id)?;
        if a.reviewer != reviewer || a.status != ST_ACTIVE {
            return Err(Error::InvalidState);
        }
        let mut m = a
            .milestones
            .get(milestone)
            .ok_or(Error::InvalidMilestones)?;
        if m.status != MS_SUBMITTED {
            return Err(Error::InvalidState);
        }
        m.status = MS_REVISION_REQUESTED;
        m.evidence = None;
        a.milestones.set(milestone, m);
        save(&env, id, &a);
        env.events()
            .publish((symbol_short!("revision"), id, milestone), ());
        Ok(())
    }

    /// Reviewer approves a submitted milestone; payment releases atomically.
    /// A milestone can be paid exactly once. Approval from
    /// REVISION_REQUESTED or DISPUTED is rejected (only SUBMITTED pays).
    pub fn approve(env: Env, reviewer: Address, id: u64, milestone: u32) -> Result<(), Error> {
        reviewer.require_auth();
        let mut a = load(&env, id)?;
        if a.reviewer != reviewer || a.status != ST_ACTIVE {
            return Err(Error::InvalidState);
        }
        let mut m = a
            .milestones
            .get(milestone)
            .ok_or(Error::InvalidMilestones)?;
        if m.status == MS_RELEASED {
            return Err(Error::AlreadySettled);
        }
        if m.status != MS_SUBMITTED {
            return Err(Error::InvalidState);
        }
        if remaining(&a) < m.amount {
            return Err(Error::AccountingMismatch);
        }
        let client = token::Client::new(&env, &a.asset);
        client.transfer(&env.current_contract_address(), &a.worker, &m.amount);
        a.released += m.amount;
        m.status = MS_RELEASED;
        let amount = m.amount;
        a.milestones.set(milestone, m);
        refresh_status_after_settle(&mut a);
        save(&env, id, &a);
        env.events()
            .publish((symbol_short!("released"), id, milestone), amount);
        Ok(())
    }

    /// Raise a dispute over a submitted milestone. Only the owner, worker,
    /// or reviewer may raise one (the resolver and strangers may not),
    /// only while the agreement is ACTIVE. The milestone moves to
    /// DISPUTED with its evidence retained for the resolver, and the
    /// agreement moves to DISPUTED, which blocks submit / approve /
    /// request_revision / cancel / further disputes until resolution.
    pub fn raise_dispute(
        env: Env,
        caller: Address,
        id: u64,
        milestone: u32,
    ) -> Result<(), Error> {
        caller.require_auth();
        let mut a = load(&env, id)?;
        if caller != a.owner && caller != a.worker && caller != a.reviewer {
            return Err(Error::InvalidState);
        }
        if a.status != ST_ACTIVE {
            return Err(Error::InvalidState);
        }
        let mut m = a
            .milestones
            .get(milestone)
            .ok_or(Error::InvalidMilestones)?;
        if m.status != MS_SUBMITTED {
            return Err(Error::InvalidState);
        }
        m.status = MS_DISPUTED;
        a.milestones.set(milestone, m);
        a.status = ST_DISPUTED;
        save(&env, id, &a);
        env.events()
            .publish((symbol_short!("disputed"), id, milestone), ());
        Ok(())
    }

    /// Resolve a dispute. Only the designated resolver may call this, and
    /// only on the milestone that is actually DISPUTED — the resolver
    /// cannot touch any other milestone and cannot choose an amount:
    /// exactly the disputed milestone's amount moves, either released to
    /// the worker (`release_to_worker == true`) or refunded to the owner
    /// (`false`). Afterwards the agreement returns to ACTIVE, or becomes
    /// terminal (COMPLETED if every milestone was released, SETTLED if
    /// any was refunded) once all milestones are settled. Resolving an
    /// already-resolved dispute fails because the agreement is no longer
    /// DISPUTED and the milestone is settled.
    pub fn resolve_dispute(
        env: Env,
        resolver: Address,
        id: u64,
        milestone: u32,
        release_to_worker: bool,
    ) -> Result<(), Error> {
        resolver.require_auth();
        let mut a = load(&env, id)?;
        if a.resolver != resolver || a.status != ST_DISPUTED {
            return Err(Error::InvalidState);
        }
        let mut m = a
            .milestones
            .get(milestone)
            .ok_or(Error::InvalidMilestones)?;
        if m.status != MS_DISPUTED {
            return Err(Error::InvalidState);
        }
        if remaining(&a) < m.amount {
            return Err(Error::AccountingMismatch);
        }
        let amount = m.amount;
        let client = token::Client::new(&env, &a.asset);
        if release_to_worker {
            client.transfer(&env.current_contract_address(), &a.worker, &amount);
            a.released += amount;
            m.status = MS_RELEASED;
        } else {
            client.transfer(&env.current_contract_address(), &a.owner, &amount);
            a.refunded += amount;
            m.status = MS_REFUNDED;
        }
        a.milestones.set(milestone, m);
        refresh_status_after_settle(&mut a);
        save(&env, id, &a);
        env.events().publish(
            (symbol_short!("resolved"), id, milestone),
            (amount, release_to_worker),
        );
        Ok(())
    }

    /// Owner reclaims an expired, never-submitted milestone. Only the
    /// agreement owner may call this, only while the agreement is ACTIVE
    /// (a DISPUTED agreement must be resolved first), and only when a
    /// non-zero deadline has strictly passed (ledger timestamp >
    /// deadline). The milestone must be PENDING or REVISION_REQUESTED:
    /// SUBMITTED work keeps its normal approve / revision / dispute path
    /// after the deadline, and RELEASED / REFUNDED milestones are already
    /// settled, so a second claim always fails. Exactly the milestone's
    /// amount is refunded to the owner, the milestone becomes REFUNDED,
    /// and the agreement turns terminal (SETTLED, since a refund
    /// occurred) once every milestone is settled.
    pub fn claim_expired(
        env: Env,
        owner: Address,
        id: u64,
        milestone: u32,
    ) -> Result<(), Error> {
        owner.require_auth();
        let mut a = load(&env, id)?;
        if a.owner != owner || a.status != ST_ACTIVE {
            return Err(Error::InvalidState);
        }
        if a.deadline == 0 || env.ledger().timestamp() <= a.deadline {
            return Err(Error::InvalidState);
        }
        let mut m = a
            .milestones
            .get(milestone)
            .ok_or(Error::InvalidMilestones)?;
        if m.status == MS_RELEASED || m.status == MS_REFUNDED {
            return Err(Error::AlreadySettled);
        }
        if m.status != MS_PENDING && m.status != MS_REVISION_REQUESTED {
            return Err(Error::InvalidState);
        }
        if remaining(&a) < m.amount {
            return Err(Error::AccountingMismatch);
        }
        let amount = m.amount;
        let client = token::Client::new(&env, &a.asset);
        client.transfer(&env.current_contract_address(), &a.owner, &amount);
        a.refunded += amount;
        m.status = MS_REFUNDED;
        a.milestones.set(milestone, m);
        refresh_status_after_settle(&mut a);
        save(&env, id, &a);
        env.events()
            .publish((symbol_short!("expired"), id, milestone), amount);
        Ok(())
    }

    /// Owner may cancel and reclaim escrow only before worker acceptance.
    pub fn cancel(env: Env, owner: Address, id: u64) -> Result<(), Error> {
        owner.require_auth();
        let mut a = load(&env, id)?;
        if a.owner != owner {
            return Err(Error::InvalidState);
        }
        if a.status == ST_CREATED {
            a.status = ST_CANCELLED;
            save(&env, id, &a);
            return Ok(());
        }
        if a.status != ST_FUNDED {
            return Err(Error::InvalidState);
        }
        let amount = remaining(&a);
        if amount <= 0 {
            return Err(Error::AccountingMismatch);
        }
        let client = token::Client::new(&env, &a.asset);
        client.transfer(&env.current_contract_address(), &owner, &amount);
        a.refunded += amount;
        for i in 0..a.milestones.len() {
            let mut m = a.milestones.get(i).unwrap();
            m.status = MS_REFUNDED;
            a.milestones.set(i, m);
        }
        a.status = ST_CANCELLED;
        save(&env, id, &a);
        env.events()
            .publish((symbol_short!("refunded"), id), amount);
        Ok(())
    }

    pub fn get_agreement(env: Env, id: u64) -> Result<Agreement, Error> {
        load(&env, id)
    }

    /// (funded, released, refunded, remaining) — invariant:
    /// funded == released + refunded + remaining, remaining >= 0.
    pub fn get_accounting(env: Env, id: u64) -> Result<(i128, i128, i128, i128), Error> {
        let a = load(&env, id)?;
        Ok((a.funded, a.released, a.refunded, remaining(&a)))
    }
}

#[cfg(test)]
mod test;
