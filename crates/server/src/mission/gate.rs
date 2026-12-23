//! The completion gate: may a mission be called done? Pure, no file system access; whether a
//! file proof really exists is checked later, where the file system is at hand.

use super::{ContractStatus, Missing, MissionWithSteps, Proof, ProofKind, Step, StepStatus};

/// What still stops the mission from being done, in step order. Empty means it may be done.
///
/// Only active steps count. Every one must be done or skipped; a skipped step needs a reason.
/// A done step with a required proof kind needs a non-empty proof of that kind (or one the user
/// confirmed), and a delegation proof only counts when the delegation itself ended `done`.
pub fn check(m: &MissionWithSteps) -> Vec<Missing> {
    let mut steps: Vec<&Step> = m.active_steps().collect();
    if steps.is_empty() {
        return vec![Missing::NoSteps];
    }
    steps.sort_by_key(|s| s.position);
    steps.into_iter().filter_map(missing_for).collect()
}

fn missing_for(step: &Step) -> Option<Missing> {
    let position = step.position;
    let title = step.title.clone();
    match step.status {
        StepStatus::Skipped => step
            .note
            .as_deref()
            .is_none_or(|note| note.trim().is_empty())
            .then_some(Missing::SkipWithoutReason { position, title }),
        StepStatus::Done => proof_problem(step, position, title),
        StepStatus::Todo | StepStatus::Running | StepStatus::Blocked | StepStatus::Failed => {
            Some(Missing::StepOpen { position, title })
        }
    }
}

/// What is wrong with the proof of a step that is (about to be) done. Shared with the store so a
/// proof the gate would refuse is never accepted.
pub(crate) fn proof_problem(step: &Step, position: i64, title: String) -> Option<Missing> {
    let proof = step
        .proof
        .as_ref()
        .filter(|proof| !proof.value.trim().is_empty());
    let Some(expected) = step.proof_kind else {
        return proof
            .filter(|proof| delegation_unfinished(proof))
            .map(|_| Missing::DelegationNotDone { position, title });
    };
    let Some(proof) = proof else {
        return Some(Missing::ProofMissing {
            position,
            title,
            kind: expected,
        });
    };
    if proof.kind != expected && proof.kind != ProofKind::UserConfirmed {
        return Some(Missing::ProofWrongKind {
            position,
            title,
            expected,
            given: proof.kind,
        });
    }
    delegation_unfinished(proof).then_some(Missing::DelegationNotDone { position, title })
}

fn delegation_unfinished(proof: &Proof) -> bool {
    proof.kind == ProofKind::Delegation && proof.status != Some(ContractStatus::Done)
}

#[cfg(test)]
mod tests {
    use super::super::tests::step;
    use super::*;
    use crate::mission::{ChatRef, Mission, MissionStatus};

    fn mission(steps: Vec<Step>) -> MissionWithSteps {
        MissionWithSteps {
            mission: Mission {
                id: 1,
                chat: ChatRef::Direct("ava".into()),
                owner: "ava".into(),
                title: "T".into(),
                goal: "T".into(),
                done_when: String::new(),
                status: MissionStatus::Verifying,
                revision: 1,
                origin_message: None,
                created_at: 0,
                updated_at: 0,
                finished_at: None,
            },
            steps,
        }
    }

    fn proof(kind: ProofKind, value: &str, status: Option<ContractStatus>) -> Proof {
        Proof {
            kind,
            value: value.into(),
            status,
            at: 1,
        }
    }

    fn done(position: i64, kind: Option<ProofKind>, proof: Option<Proof>) -> Step {
        Step {
            proof_kind: kind,
            proof,
            ..step(position, StepStatus::Done, None)
        }
    }

    #[test]
    fn no_active_step_means_no_steps() {
        assert_eq!(check(&mission(vec![])), [Missing::NoSteps]);
        let only_replaced = mission(vec![step(1, StepStatus::Skipped, Some(2))]);
        assert_eq!(check(&only_replaced), [Missing::NoSteps]);
    }

    #[test]
    fn closed_steps_without_requirements_pass() {
        let skipped = Step {
            note: Some("not needed".into()),
            ..step(2, StepStatus::Skipped, None)
        };
        assert!(check(&mission(vec![done(1, None, None), skipped])).is_empty());
    }

    #[test]
    fn every_unfinished_status_is_open() {
        for status in [
            StepStatus::Todo,
            StepStatus::Running,
            StepStatus::Blocked,
            StepStatus::Failed,
        ] {
            assert_eq!(
                check(&mission(vec![step(3, status, None)])),
                [Missing::StepOpen {
                    position: 3,
                    title: "Step 3".into()
                }],
                "{status:?}"
            );
        }
    }

    #[test]
    fn a_skip_needs_a_reason() {
        for note in [None, Some(String::new()), Some("  \n".to_string())] {
            let s = Step {
                note,
                ..step(1, StepStatus::Skipped, None)
            };
            assert_eq!(
                check(&mission(vec![s])),
                [Missing::SkipWithoutReason {
                    position: 1,
                    title: "Step 1".into()
                }]
            );
        }
    }

    #[test]
    fn a_required_proof_must_be_there_and_not_blank() {
        let expected = [Missing::ProofMissing {
            position: 1,
            title: "Step 1".into(),
            kind: ProofKind::File,
        }];
        assert_eq!(
            check(&mission(vec![done(1, Some(ProofKind::File), None)])),
            expected
        );
        let blank = proof(ProofKind::File, "  ", None);
        assert_eq!(
            check(&mission(vec![done(1, Some(ProofKind::File), Some(blank))])),
            expected
        );
    }

    #[test]
    fn the_proof_kind_must_match_unless_the_user_confirmed() {
        let wrong = proof(ProofKind::Text, "a note", None);
        assert_eq!(
            check(&mission(vec![done(1, Some(ProofKind::File), Some(wrong))])),
            [Missing::ProofWrongKind {
                position: 1,
                title: "Step 1".into(),
                expected: ProofKind::File,
                given: ProofKind::Text
            }]
        );
        let right = proof(ProofKind::File, "/a/b.txt", None);
        let confirmed = proof(ProofKind::UserConfirmed, "ok", None);
        let command = proof(ProofKind::Command, "exit 0: all passed", None);
        assert!(check(&mission(vec![done(1, Some(ProofKind::File), Some(right))])).is_empty());
        assert!(
            check(&mission(vec![done(
                1,
                Some(ProofKind::File),
                Some(confirmed)
            )]))
            .is_empty()
        );
        assert!(
            check(&mission(vec![done(
                1,
                Some(ProofKind::Command),
                Some(command)
            )]))
            .is_empty()
        );
    }

    #[test]
    fn a_delegation_proof_counts_only_when_it_ended_done() {
        let not_done = Missing::DelegationNotDone {
            position: 1,
            title: "Step 1".into(),
        };
        for status in [
            None,
            Some(ContractStatus::Partial),
            Some(ContractStatus::Blocked),
        ] {
            let p = proof(ProofKind::Delegation, "7", status);
            assert_eq!(
                check(&mission(vec![done(
                    1,
                    Some(ProofKind::Delegation),
                    Some(p)
                )])),
                std::slice::from_ref(&not_done),
                "{status:?}"
            );
        }
        let p = proof(ProofKind::Delegation, "7", Some(ContractStatus::Done));
        assert!(
            check(&mission(vec![done(
                1,
                Some(ProofKind::Delegation),
                Some(p)
            )]))
            .is_empty()
        );
        // Also without a required kind, or when the user confirmed in its place.
        let loose = proof(ProofKind::Delegation, "7", None);
        assert_eq!(
            check(&mission(vec![done(1, None, Some(loose))])),
            [not_done]
        );
    }

    #[test]
    fn replaced_steps_are_ignored_and_the_order_follows_the_position() {
        let mut steps = vec![
            step(5, StepStatus::Todo, None),
            step(2, StepStatus::Failed, Some(2)),
            step(3, StepStatus::Running, None),
            done(1, None, None),
        ];
        steps.swap(0, 3);
        let positions: Vec<i64> = check(&mission(steps))
            .into_iter()
            .map(|missing| match missing {
                Missing::StepOpen { position, .. } => position,
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(positions, [3, 5]);
    }
}
