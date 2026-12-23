//! Allowed status moves for missions and steps. Pure: no database, no clock.
//!
//! `*_sources(to)` is the single table; `*_can_move` is derived from it. A move into the same
//! state is never allowed and terminal states have no way out.

use super::{MissionStatus, StepStatus};

/// The states a mission may move into `to` from.
pub fn mission_sources(to: MissionStatus) -> &'static [MissionStatus] {
    use MissionStatus::*;
    match to {
        Planning => &[],
        Running => &[Planning, WaitingUser, WaitingMac, PausedLimit, Verifying],
        WaitingUser => &[Planning, Running, Verifying],
        WaitingMac | PausedLimit | Verifying => &[Running],
        Done => &[Verifying],
        Failed | Cancelled => &[
            Planning,
            Running,
            WaitingUser,
            WaitingMac,
            PausedLimit,
            Verifying,
        ],
    }
}

/// Whether a mission may move from `from` to `to`.
pub fn mission_can_move(from: MissionStatus, to: MissionStatus) -> bool {
    mission_sources(to).contains(&from)
}

/// The states a step may move into `to` from.
pub fn step_sources(to: StepStatus) -> &'static [StepStatus] {
    use StepStatus::*;
    match to {
        Todo => &[],
        Running => &[Todo, Blocked, Failed],
        Done => &[Todo, Running, Blocked],
        Blocked => &[Todo, Running],
        Skipped => &[Todo, Running, Blocked, Failed],
        Failed => &[Todo, Running, Blocked],
    }
}

/// Whether a step may move from `from` to `to`.
#[cfg_attr(not(test), expect(dead_code, reason = "step 6 phase 3 and 4 use it"))]
pub fn step_can_move(from: StepStatus, to: StepStatus) -> bool {
    step_sources(to).contains(&from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use MissionStatus as M;
    use StepStatus as S;

    const MISSION_MOVES: &[(M, M)] = &[
        (M::Planning, M::Running),
        (M::Planning, M::WaitingUser),
        (M::Planning, M::Failed),
        (M::Planning, M::Cancelled),
        (M::Running, M::WaitingUser),
        (M::Running, M::WaitingMac),
        (M::Running, M::PausedLimit),
        (M::Running, M::Verifying),
        (M::Running, M::Failed),
        (M::Running, M::Cancelled),
        (M::WaitingUser, M::Running),
        (M::WaitingUser, M::Failed),
        (M::WaitingUser, M::Cancelled),
        (M::WaitingMac, M::Running),
        (M::WaitingMac, M::Failed),
        (M::WaitingMac, M::Cancelled),
        (M::PausedLimit, M::Running),
        (M::PausedLimit, M::Failed),
        (M::PausedLimit, M::Cancelled),
        (M::Verifying, M::Done),
        (M::Verifying, M::Running),
        (M::Verifying, M::WaitingUser),
        (M::Verifying, M::Failed),
        (M::Verifying, M::Cancelled),
    ];

    const STEP_MOVES: &[(S, S)] = &[
        (S::Todo, S::Running),
        (S::Todo, S::Done),
        (S::Todo, S::Blocked),
        (S::Todo, S::Skipped),
        (S::Todo, S::Failed),
        (S::Running, S::Done),
        (S::Running, S::Blocked),
        (S::Running, S::Skipped),
        (S::Running, S::Failed),
        (S::Blocked, S::Running),
        (S::Blocked, S::Done),
        (S::Blocked, S::Skipped),
        (S::Blocked, S::Failed),
        (S::Failed, S::Running),
        (S::Failed, S::Skipped),
    ];

    #[test]
    fn every_mission_pair_matches_the_written_list() {
        let mut checked = 0;
        for from in M::ALL {
            for to in M::ALL {
                assert_eq!(
                    mission_can_move(from, to),
                    MISSION_MOVES.contains(&(from, to)),
                    "{from:?} -> {to:?}"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 81);
    }

    #[test]
    fn every_step_pair_matches_the_written_list() {
        let mut checked = 0;
        for from in S::ALL {
            for to in S::ALL {
                assert_eq!(
                    step_can_move(from, to),
                    STEP_MOVES.contains(&(from, to)),
                    "{from:?} -> {to:?}"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 36);
    }

    #[test]
    fn sources_are_all_states_that_can_move_there() {
        for to in M::ALL {
            let expected: Vec<M> = M::ALL
                .into_iter()
                .filter(|&from| mission_can_move(from, to))
                .collect();
            assert_eq!(mission_sources(to), expected.as_slice(), "{to:?}");
        }
        for to in S::ALL {
            let expected: Vec<S> = S::ALL
                .into_iter()
                .filter(|&from| step_can_move(from, to))
                .collect();
            assert_eq!(step_sources(to), expected.as_slice(), "{to:?}");
        }
    }

    #[test]
    fn terminal_states_have_no_way_out_and_never_repeat() {
        for from in M::ALL {
            assert!(!mission_can_move(from, from));
            if from.is_terminal() {
                assert!(M::ALL.into_iter().all(|to| !mission_can_move(from, to)));
            }
        }
        for from in S::ALL {
            assert!(!step_can_move(from, from));
            if from.is_closed() {
                assert!(S::ALL.into_iter().all(|to| !step_can_move(from, to)));
            }
        }
    }

    #[test]
    fn done_is_only_reachable_from_verifying() {
        for from in M::ALL {
            assert_eq!(mission_can_move(from, M::Done), from == M::Verifying);
        }
    }
}
