#![no_std]
//! AGENTPACT — programmable milestone escrow for human and AI-agent work.
//! Testnet prototype. The contract is the authoritative ledger: agreement
//! state, escrow accounting, and every authorized transition live here.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, token, Address, BytesN,
    Env, Vec,
};

pub const MAX_MILESTONES: u32 = 10;

// Agreement status
pub const ST_CREATED: u32 = 0;
pub const ST_FUNDED: u32 = 1;
pub const ST_ACTIVE: u32 = 2;
pub const ST_COMPLETED: u32 = 3;
pub const ST_CANCELLED: u32 = 4;

// Milestone status
pub const MS_PENDING: u32 = 0;
pub const MS_SUBMITTED: u32 = 1;
pub const MS_RELEASED: u32 = 2;
pub const MS_REFUNDED: u32 = 3;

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

#[contract]
pub struct AgentPact;

#[contractimpl]
impl AgentPact {
    /// Create an unfunded agreement. Only the owner may create their own.
    pub fn create(
        env: Env,
        owner: Address,
        worker: Address,
        reviewer: Address,
        asset: Address,
        amounts: Vec<i128>,
        spec_hash: BytesN<32>,
    ) -> Result<u64, Error> {
        owner.require_auth();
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
        let mut m = a
            .milestones
            .get(milestone)
            .ok_or(Error::InvalidMilestones)?;
        if m.status != MS_PENDING {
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

    /// Reviewer approves a submitted milestone; payment releases atomically.
    /// A milestone can be paid exactly once.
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
        if a.released == a.funded {
            a.status = ST_COMPLETED;
        }
        save(&env, id, &a);
        env.events()
            .publish((symbol_short!("released"), id, milestone), amount);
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
