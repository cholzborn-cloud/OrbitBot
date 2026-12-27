//! The run slots: how many turns run at once, server-wide. A child module of `runner`. The limit
//! is chosen in the app, else `MAX_CONCURRENT_RUNS` (`run_limit.rs`), and can change while
//! turns run.
//!
//! An Orbi that waits for an answer (`botctl ask`, a handoff, an approval card) does nothing
//! while it waits, so it lends its slot. Asking an Orbi that is free, it lends the slot straight
//! to that Orbi's turns, ahead of every turn waiting in line; otherwise the next turn in line
//! gets it. When the wait is over the Orbi takes a slot back before anybody in line. If none
//! frees up within `SLOT_RETURN`, it goes on above the limit, and the next freed slot then goes
//! to nobody. Besides a just lowered limit this is the only time more turns run than the limit
//! allows, and only until one ends.
//!
//! The lender's turn can end before its wait does (a stop, a pause, the run time limit while a
//! card or `botctl ask` still waits). Whichever of the two ends second settles the slot, under
//! one lock, so a slot is never counted twice or lost.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::oneshot;

/// How long a waiting Orbi waits for a slot back before it goes on above the limit.
#[cfg(not(test))]
const SLOT_RETURN: Duration = Duration::from_secs(10);
#[cfg(test)]
const SLOT_RETURN: Duration = Duration::from_secs(2);

pub(super) struct RunSlots {
    pool: Mutex<Pool>,
}

struct Pool {
    limit: usize,
    /// Slots in use, including lent ones and an Orbi that came back above the limit.
    used: usize,
    /// Drains waiting for a slot, oldest first.
    line: VecDeque<oneshot::Sender<RunSlot>>,
    /// Orbis whose wait is over, taking their lent slot back. They come before the line.
    returns: VecDeque<oneshot::Sender<RunSlot>>,
    /// Slots lent to the turns of one Orbi, by loan number.
    loans: HashMap<u64, Loan>,
    /// Slots handed out and not dropped yet, by number.
    alive: HashSet<u64>,
    /// Slots lent out while their Orbi waits, by the number of the lender's slot.
    parks: HashMap<u64, Park>,
    next: u64,
}

struct Loan {
    /// The asked Orbi whose turns may run on the slot.
    to: String,
    /// One of its turns runs on it now.
    claimed: bool,
    /// The lender's turn ended while a turn ran on the loan: when that turn ends, it frees what
    /// the lender's slot was (`None`: a slot of its own, `Some`: a loan it ran on).
    orphan: Option<Option<u64>>,
}

struct Park {
    /// The loan to the asked Orbi, while the lender has not taken it back.
    loan: Option<u64>,
    /// The lender's own slot is gone (its turn ended first): nothing to take back.
    owner_gone: bool,
}

/// One run slot. Dropping it frees the slot (or gives a lent one back to its lender).
pub(super) struct RunSlot {
    slots: Arc<RunSlots>,
    id: u64,
    loan: Option<u64>,
    armed: bool,
}

impl RunSlot {
    /// The slot's number, for lending it (`RunSlots::park`).
    pub(super) fn id(&self) -> u64 {
        self.id
    }
}

impl Drop for RunSlot {
    fn drop(&mut self) {
        if self.armed {
            self.slots.release(self.id, self.loan);
        }
    }
}

impl RunSlots {
    pub(super) fn new(limit: usize) -> Arc<Self> {
        Arc::new(Self {
            pool: Mutex::new(Pool {
                limit,
                used: 0,
                line: VecDeque::new(),
                returns: VecDeque::new(),
                loans: HashMap::new(),
                alive: HashSet::new(),
                parks: HashMap::new(),
                next: 0,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Pool> {
        self.pool.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn unit(self: &Arc<Self>, pool: &mut Pool, loan: Option<u64>) -> RunSlot {
        let id = pool.next;
        pool.next += 1;
        pool.alive.insert(id);
        RunSlot {
            slots: self.clone(),
            id,
            loan,
            armed: true,
        }
    }

    /// Forgets a slot without freeing it: its place is counted elsewhere. Safe under the lock.
    fn disarm(pool: &mut Pool, mut slot: RunSlot) {
        pool.alive.remove(&slot.id);
        slot.armed = false;
    }

    /// A new limit, at once. Raising it starts who waits. Lowering it takes no slot away: running
    /// turns end as they would, and nothing new starts until fewer run than the limit. (A turn on a
    /// lent slot still starts: its slot is counted already and the lender waits for it.)
    pub(super) fn set_limit(self: &Arc<Self>, limit: usize) {
        let mut pool = self.lock();
        pool.limit = limit;
        self.grant(&mut pool);
    }

    /// A slot lent to this Orbi, else a free one nobody waits for.
    fn take(self: &Arc<Self>, pool: &mut Pool, bot_id: &str) -> Option<RunSlot> {
        if let Some((&id, loan)) = pool
            .loans
            .iter_mut()
            .find(|(_, loan)| loan.to == bot_id && !loan.claimed && loan.orphan.is_none())
        {
            loan.claimed = true;
            return Some(self.unit(pool, Some(id)));
        }
        // Anybody waiting would have got a free slot already.
        if pool.used < pool.limit {
            pool.used += 1;
            return Some(self.unit(pool, None));
        }
        None
    }

    /// A slot for a turn of `bot_id` without waiting, if there is one.
    pub(super) fn try_acquire(self: &Arc<Self>, bot_id: &str) -> Option<RunSlot> {
        let mut pool = self.lock();
        self.take(&mut pool, bot_id)
    }

    /// A slot for a turn of `bot_id`, waiting in line for one if needed.
    pub(super) async fn acquire(self: &Arc<Self>, bot_id: &str) -> RunSlot {
        loop {
            let rx = {
                let mut pool = self.lock();
                if let Some(slot) = self.take(&mut pool, bot_id) {
                    return slot;
                }
                let (tx, rx) = oneshot::channel();
                pool.line.push_back(tx);
                rx
            };
            if let Ok(slot) = rx.await {
                return slot;
            }
        }
    }

    /// Gives free slots to who waits: Orbis taking theirs back first, then the line.
    fn grant(self: &Arc<Self>, pool: &mut Pool) {
        while pool.used < pool.limit {
            let Some(tx) = pool.returns.pop_front().or_else(|| pool.line.pop_front()) else {
                break;
            };
            pool.used += 1;
            let slot = self.unit(pool, None);
            if let Err(slot) = tx.send(slot) {
                // Nobody waits there any more.
                Self::disarm(pool, slot);
                pool.used -= 1;
            }
        }
    }

    /// Frees one place: a slot of its own (`None`) or the loan a turn ran on.
    fn free(self: &Arc<Self>, pool: &mut Pool, loan: Option<u64>) {
        if let Some(id) = loan
            && let Some(entry) = pool.loans.get_mut(&id)
        {
            match entry.orphan.take() {
                // The lender is gone: what it held is freed now.
                Some(lender) => {
                    pool.loans.remove(&id);
                    self.free(pool, lender);
                }
                // The lender still waits: the slot stays its own, for the asked Orbi's next
                // turn or for the lender, which then goes on at once.
                None => entry.claimed = false,
            }
            return;
        }
        debug_assert!(pool.used > 0, "a run slot was freed twice");
        pool.used = pool.used.saturating_sub(1);
        self.grant(pool);
    }

    fn release(self: &Arc<Self>, id: u64, loan: Option<u64>) {
        let mut guard = self.lock();
        let pool = &mut *guard;
        pool.alive.remove(&id);
        let Some(park) = pool.parks.get_mut(&id) else {
            return self.free(pool, loan);
        };
        // The turn ended while its slot is lent: the wait settles nothing any more.
        park.owner_gone = true;
        match park.loan.take() {
            Some(lent) => match pool.loans.get_mut(&lent) {
                // The asked Orbi works on it: its turn frees the slot when it ends.
                Some(entry) if entry.claimed => entry.orphan = Some(loan),
                // Nobody runs on it: free it now.
                Some(_) => {
                    pool.loans.remove(&lent);
                    self.free(pool, loan);
                }
                None => {}
            },
            // Lent to the line, so already free. A loan this slot ran on was given with it.
            None => {
                if let Some(own) = loan {
                    pool.loans.remove(&own);
                }
            }
        }
    }

    /// Lends slot `owner` while its Orbi waits: with `to` to that Orbi's turns only, else to the
    /// line. None if the slot is gone or already lent (one turn waiting twice at once).
    pub(super) fn park(self: &Arc<Self>, owner: u64, to: Option<&str>) -> Option<ParkedSlot> {
        let mut guard = self.lock();
        let pool = &mut *guard;
        if !pool.alive.contains(&owner) || pool.parks.contains_key(&owner) {
            return None;
        }
        let loan = match to {
            Some(to) => {
                let id = pool.next;
                pool.next += 1;
                pool.loans.insert(
                    id,
                    Loan {
                        to: to.to_owned(),
                        claimed: false,
                        orphan: None,
                    },
                );
                Some(id)
            }
            None => {
                debug_assert!(pool.used > 0, "a lent slot is counted");
                pool.used = pool.used.saturating_sub(1);
                self.grant(pool);
                None
            }
        };
        pool.parks.insert(
            owner,
            Park {
                loan,
                owner_gone: false,
            },
        );
        Some(ParkedSlot {
            slots: self.clone(),
            owner,
            finished: false,
        })
    }

    /// Ends the park of `owner` without waiting, if that settles it: true when nothing more is
    /// needed. Otherwise the lender needs a slot that is not free now.
    fn settle_park(pool: &mut Pool, owner: u64) -> bool {
        let Some(park) = pool.parks.get_mut(&owner) else {
            return true;
        };
        if park.owner_gone {
            pool.parks.remove(&owner);
            return true;
        }
        // A loan nobody runs on comes back as it was. One the asked Orbi works on becomes an
        // ordinary slot of that turn, and the lender needs another.
        if let Some(lent) = park.loan.take()
            && pool.loans.remove(&lent).is_some_and(|loan| !loan.claimed)
        {
            pool.parks.remove(&owner);
            return true;
        }
        if pool.used < pool.limit {
            pool.used += 1;
            pool.parks.remove(&owner);
            return true;
        }
        false
    }

    /// The wait is over: takes the lent slot back, before anybody in line. After `SLOT_RETURN`
    /// the Orbi goes on above the limit. If its turn ended meanwhile, nothing is taken.
    async fn take_back(self: &Arc<Self>, owner: u64) {
        let mut rx = {
            let mut pool = self.lock();
            if Self::settle_park(&mut pool, owner) {
                return;
            }
            let (tx, rx) = oneshot::channel();
            pool.returns.push_back(tx);
            rx
        };
        let got = match tokio::time::timeout(SLOT_RETURN, &mut rx).await {
            Ok(Ok(slot)) => Some(slot),
            _ => {
                rx.close();
                rx.try_recv().ok()
            }
        };
        let mut guard = self.lock();
        let pool = &mut *guard;
        let gone = pool.parks.remove(&owner).is_none_or(|park| park.owner_gone);
        match (got, gone) {
            // The slot is the lender's again: it frees with the lender's own turn.
            (Some(slot), false) => Self::disarm(pool, slot),
            // The lender's turn ended while it waited for this one: nobody needs it.
            (Some(slot), true) => {
                Self::disarm(pool, slot);
                self.free(pool, None);
            }
            (None, false) => pool.used += 1,
            (None, true) => {}
        }
    }

    /// `take_back` without a runtime to wait in: above the limit at once if nothing is free.
    fn take_back_now(&self, owner: u64) {
        let mut pool = self.lock();
        if !Self::settle_park(&mut pool, owner) {
            pool.used += 1;
            pool.parks.remove(&owner);
        }
    }

    /// Tests: slots nobody uses.
    #[cfg(test)]
    pub(super) fn available(&self) -> usize {
        let pool = self.lock();
        pool.limit.saturating_sub(pool.used)
    }
}

/// The slot of an Orbi that waits for an answer, lent out until the wait is over.
pub(super) struct ParkedSlot {
    slots: Arc<RunSlots>,
    owner: u64,
    finished: bool,
}

impl ParkedSlot {
    /// Takes the lent slot back before the waiting Orbi goes on.
    pub(super) async fn finish(mut self) {
        self.slots.take_back(self.owner).await;
        self.finished = true;
    }
}

impl Drop for ParkedSlot {
    /// The waiting request was cut off: the slot still has to come back.
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        let (slots, owner) = (self.slots.clone(), self.owner);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move { slots.take_back(owner).await });
        } else {
            slots.take_back_now(owner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn a_raised_limit_starts_who_waits_at_once() {
        let slots = RunSlots::new(1);
        let a = slots.try_acquire("a").unwrap();
        let b = wait_for(&slots, "b");
        let c = wait_for(&slots, "c");
        settle().await;
        slots.set_limit(2);
        let b = b.await.unwrap();
        settle().await;
        assert!(!c.is_finished(), "two slots, two turns");
        slots.set_limit(1000);
        let c = c.await.unwrap();
        assert_eq!(slots.available(), 997);
        drop((a, b, c));
        assert_eq!(slots.available(), 1000);
    }

    #[tokio::test]
    async fn a_lowered_limit_stops_nothing_and_starts_nothing_above_it() {
        let slots = RunSlots::new(3);
        let a = slots.try_acquire("a").unwrap();
        let b = slots.try_acquire("b").unwrap();
        let c = slots.try_acquire("c").unwrap();
        slots.set_limit(1);
        let d = wait_for(&slots, "d");
        settle().await;
        drop(a);
        drop(b);
        settle().await;
        assert!(!d.is_finished(), "C still fills the one slot");
        assert!(slots.try_acquire("e").is_none());
        drop(c);
        drop(d.await.unwrap());
        assert_eq!(slots.available(), 1);
    }

    #[tokio::test]
    async fn lent_slots_survive_a_lowered_limit() {
        // Lent to another Orbi, then the limit drops.
        let slots = RunSlots::new(2);
        let a = slots.try_acquire("a").unwrap();
        let x = slots.try_acquire("x").unwrap();
        let parked = slots.park(a.id(), Some("b")).unwrap();
        slots.set_limit(1);
        let b = slots.try_acquire("b").expect("the lender waits for it");
        drop(b);
        parked.finish().await;
        let c = wait_for(&slots, "c");
        settle().await;
        drop(a);
        settle().await;
        assert!(!c.is_finished(), "X fills the one slot");
        drop(x);
        drop(c.await.unwrap());
        assert_eq!(slots.available(), 1);
        // Lent to the line (an approval card), then the limit drops.
        slots.set_limit(2);
        let a = slots.try_acquire("a").unwrap();
        let parked = slots.park(a.id(), None).unwrap();
        let c = slots.try_acquire("c").unwrap();
        let d = slots.try_acquire("d").unwrap();
        slots.set_limit(1);
        let back = tokio::spawn(parked.finish());
        settle().await;
        assert!(!back.is_finished());
        drop(c);
        settle().await;
        assert!(!back.is_finished(), "D still fills the one slot");
        drop(d);
        back.await.unwrap();
        drop(a);
        assert_eq!(slots.available(), 1);
    }

    fn wait_for(slots: &Arc<RunSlots>, bot: &'static str) -> tokio::task::JoinHandle<RunSlot> {
        let slots = slots.clone();
        tokio::spawn(async move { slots.acquire(bot).await })
    }

    #[tokio::test]
    async fn a_lent_slot_goes_to_the_asked_orbi_and_comes_back_before_the_line() {
        let slots = RunSlots::new(1);
        let a = slots.try_acquire("a").unwrap();
        let c = wait_for(&slots, "c");
        settle().await;
        // A asks B: B's turn starts on A's slot, ahead of C, which waited first.
        let parked = slots.park(a.id(), Some("b")).unwrap();
        let b = slots
            .try_acquire("b")
            .expect("the asked Orbi skips the line");
        settle().await;
        assert!(!c.is_finished(), "C still waits");
        let d = wait_for(&slots, "d");
        settle().await;
        // A's wait is over while B still works: A takes the slot back first.
        let back = tokio::spawn(parked.finish());
        settle().await;
        assert!(!back.is_finished());
        drop(b);
        tokio::time::timeout(SLOT_RETURN / 2, back)
            .await
            .expect("A goes on when B's turn ends, not after the time limit")
            .unwrap();
        settle().await;
        assert!(
            !c.is_finished() && !d.is_finished(),
            "A came before C and D"
        );
        drop(a);
        let c = c.await.unwrap();
        settle().await;
        assert!(!d.is_finished(), "one slot, one turn");
        drop(c);
        drop(d.await.unwrap());
        assert_eq!(slots.available(), 1);
    }

    #[tokio::test]
    async fn a_loan_that_ended_waits_for_its_lender_and_the_asked_orbis_next_turn() {
        let slots = RunSlots::new(1);
        let a = slots.try_acquire("a").unwrap();
        let c = wait_for(&slots, "c");
        settle().await;
        let parked = slots.park(a.id(), Some("b")).unwrap();
        // B's turn ends before A's wait does: the slot stays A's, not C's.
        drop(slots.try_acquire("b").unwrap());
        settle().await;
        assert!(!c.is_finished());
        // A correction for B runs on it again.
        drop(slots.try_acquire("b").expect("the asked Orbi's next turn"));
        tokio::time::timeout(SLOT_RETURN / 2, parked.finish())
            .await
            .expect("A goes on at once");
        assert!(slots.try_acquire("b").is_none(), "the loan is over");
        drop(a);
        drop(c.await.unwrap());
        assert_eq!(slots.available(), 1);
    }

    #[tokio::test]
    async fn a_lender_goes_on_above_the_limit_only_briefly() {
        let slots = RunSlots::new(1);
        let a = slots.try_acquire("a").unwrap();
        let c = wait_for(&slots, "c");
        settle().await;
        // An approval card: the slot goes to the line.
        let parked = slots.park(a.id(), None).unwrap();
        let c = tokio::time::timeout(SLOT_RETURN, c).await.unwrap().unwrap();
        let d = wait_for(&slots, "d");
        // Nothing frees up: after the time limit A goes on above the limit.
        parked.finish().await;
        assert_eq!(slots.available(), 0);
        // The next freed slot goes to nobody: back at the limit.
        drop(c);
        settle().await;
        assert!(!d.is_finished(), "D waits until the limit allows it");
        drop(a);
        drop(d.await.unwrap());
        assert_eq!(slots.available(), 1);
    }

    #[tokio::test]
    async fn a_cut_off_wait_still_returns_the_slot() {
        let slots = RunSlots::new(1);
        let a = slots.try_acquire("a").unwrap();
        let parked = slots.park(a.id(), None).unwrap();
        assert_eq!(slots.available(), 1, "another Orbi can run now");
        drop(parked);
        tokio::time::timeout(Duration::from_secs(1), async {
            while slots.available() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        drop(a);
        assert_eq!(slots.available(), 1);
        // A loan nobody used comes back as it was.
        let a = slots.try_acquire("a").unwrap();
        drop(slots.park(a.id(), Some("b")).unwrap());
        settle().await;
        assert!(slots.try_acquire("b").is_none());
        assert_eq!(slots.available(), 0);
        drop(a);
        assert_eq!(slots.available(), 1);
    }

    #[tokio::test]
    async fn one_turn_lends_its_slot_once_and_a_dropped_slot_not_at_all() {
        let slots = RunSlots::new(2);
        let a = slots.try_acquire("a").unwrap();
        let parked = slots.park(a.id(), None).unwrap();
        assert!(slots.park(a.id(), None).is_none(), "already lent");
        parked.finish().await;
        let id = a.id();
        drop(a);
        assert!(slots.park(id, None).is_none(), "that turn is over");
        assert_eq!(slots.available(), 2);
    }

    #[tokio::test]
    async fn a_turn_that_ends_before_its_wait_loses_no_slot() {
        // A stop while an approval card waits: the turn ends first, then the wait.
        let slots = RunSlots::new(1);
        let a = slots.try_acquire("a").unwrap();
        let parked = slots.park(a.id(), None).unwrap();
        drop(a);
        parked.finish().await;
        assert_eq!(slots.available(), 1);
        // The same with another turn on the lent slot meanwhile.
        let a = slots.try_acquire("a").unwrap();
        let c = wait_for(&slots, "c");
        settle().await;
        let parked = slots.park(a.id(), None).unwrap();
        let c = c.await.unwrap();
        drop(a);
        tokio::time::timeout(SLOT_RETURN / 2, parked.finish())
            .await
            .expect("nothing to take back");
        let d = wait_for(&slots, "d");
        settle().await;
        assert!(!d.is_finished(), "C still has the one slot");
        drop(c);
        drop(d.await.unwrap());
        assert_eq!(slots.available(), 1);
    }

    #[tokio::test]
    async fn a_turn_that_ends_while_taking_its_slot_back_loses_no_slot() {
        let slots = RunSlots::new(1);
        let a = slots.try_acquire("a").unwrap();
        let c = wait_for(&slots, "c");
        settle().await;
        let parked = slots.park(a.id(), None).unwrap();
        let c = c.await.unwrap();
        let back = tokio::spawn(parked.finish());
        settle().await;
        drop(a); // stopped while it waits for its slot
        drop(c);
        back.await.unwrap();
        assert_eq!(slots.available(), 1);
    }

    #[tokio::test]
    async fn a_loan_outlives_its_lender_only_until_the_asked_turn_ends() {
        let slots = RunSlots::new(1);
        let c = {
            // The asked Orbi works on the loan when the asker is stopped.
            let a = slots.try_acquire("a").unwrap();
            let parked = slots.park(a.id(), Some("b")).unwrap();
            let b = slots.try_acquire("b").unwrap();
            let c = wait_for(&slots, "c");
            settle().await;
            drop(a);
            parked.finish().await;
            settle().await;
            assert!(!c.is_finished(), "B still runs on the slot");
            assert!(slots.try_acquire("b").is_none(), "no second turn on it");
            drop(b);
            c.await.unwrap()
        };
        drop(c);
        assert_eq!(slots.available(), 1);
        // Nobody ran on the loan yet: the stop frees it at once.
        let a = slots.try_acquire("a").unwrap();
        let parked = slots.park(a.id(), Some("b")).unwrap();
        let c = wait_for(&slots, "c");
        settle().await;
        drop(a);
        let c = c.await.unwrap();
        parked.finish().await;
        assert!(slots.try_acquire("b").is_none());
        drop(c);
        assert_eq!(slots.available(), 1);
    }

    #[tokio::test]
    async fn a_turn_on_a_loan_can_lend_it_on() {
        let slots = RunSlots::new(1);
        let a = slots.try_acquire("a").unwrap();
        let outer = slots.park(a.id(), Some("b")).unwrap();
        let b = slots.try_acquire("b").unwrap();
        // B waits for an approval card: C runs on what B ran on.
        let inner = slots.park(b.id(), None).unwrap();
        let c = slots.try_acquire("c").unwrap();
        drop(b); // B is stopped while it waits
        inner.finish().await;
        let back = tokio::spawn(outer.finish());
        settle().await;
        assert!(!back.is_finished(), "C still has the slot");
        drop(c);
        back.await.unwrap();
        drop(a);
        assert_eq!(slots.available(), 1);
    }
}
