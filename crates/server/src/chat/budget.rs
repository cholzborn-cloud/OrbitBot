//! How many in-between bubbles one request may post, and where a final answer goes.
//! Pure decision, no database: the caller counts and acts on the result.

/// Interim bubbles (not final, not files) one request may post before the next is held: the announcement and up to
/// three interims with something new (CORE rule 1); the fifth is held. Four, not more, so the chat stays calm.
pub const MAX_INTERIMS: u32 = 4;

/// Why a bubble was not posted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldReason {
    /// The request already posted `MAX_INTERIMS` bubbles.
    BudgetSpent,
}

/// What to do with a bubble that an Orbi wants to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Post it as a new bubble.
    Post,
    /// Do not post it.
    Hold(HoldReason),
    /// Replace the text of this earlier final answer.
    Replace(i64),
    /// Post a new final answer, because the user already answered the old one.
    PostNew,
}

/// Decides one bubble.
///
/// - `posted_interims`: bubbles of this request already posted, files included.
/// - `prior_final`: id of this request's earlier final answer, if any.
/// - `user_after_final`: the user wrote in the chat after that final answer.
///
/// - `earlier_turn`: that final is a result of an earlier turn the user may not have seen yet, and
///   the new one is no correction of it.
///
/// A final is never held; with an earlier final it replaces it, unless the user
/// already reacted to that one or it belongs to an earlier turn (then the new final is a new
/// bubble). Files are
/// never held, but the caller counts them. Any other bubble is held from the
/// `MAX_INTERIMS`-th on.
pub fn decide(
    posted_interims: u32,
    is_final: bool,
    has_files: bool,
    prior_final: Option<i64>,
    user_after_final: bool,
    earlier_turn: bool,
) -> Decision {
    if is_final {
        return match prior_final {
            Some(_) if user_after_final || earlier_turn => Decision::PostNew,
            Some(id) => Decision::Replace(id),
            None => Decision::Post,
        };
    }
    if has_files || posted_interims < MAX_INTERIMS {
        Decision::Post
    } else {
        Decision::Hold(HoldReason::BudgetSpent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interims_post_below_the_limit() {
        for n in 0..MAX_INTERIMS {
            assert_eq!(decide(n, false, false, None, false, false), Decision::Post);
        }
    }

    #[test]
    fn the_next_interim_after_four_is_held() {
        let held = Decision::Hold(HoldReason::BudgetSpent);
        assert_eq!(MAX_INTERIMS, 4);
        assert_eq!(decide(4, false, false, None, false, false), held);
        assert_eq!(decide(5, false, false, None, false, false), held);
        assert_eq!(decide(99, false, false, None, false, false), held);
    }

    #[test]
    fn files_are_never_held() {
        assert_eq!(decide(4, false, true, None, false, false), Decision::Post);
        assert_eq!(decide(50, false, true, None, false, false), Decision::Post);
    }

    #[test]
    fn a_final_is_never_held() {
        assert_eq!(decide(4, true, false, None, false, false), Decision::Post);
        assert_eq!(decide(50, true, true, None, false, false), Decision::Post);
    }

    #[test]
    fn a_second_final_replaces_the_first() {
        assert_eq!(
            decide(1, true, false, Some(7), false, false),
            Decision::Replace(7)
        );
        assert_eq!(
            decide(9, true, true, Some(7), false, false),
            Decision::Replace(7)
        );
    }

    #[test]
    fn a_final_after_the_user_reacted_is_a_new_bubble() {
        assert_eq!(
            decide(0, true, false, Some(7), true, false),
            Decision::PostNew
        );
    }

    #[test]
    fn a_stale_user_flag_without_a_prior_final_posts_normally() {
        assert_eq!(decide(0, true, false, None, true, false), Decision::Post);
    }

    #[test]
    fn user_after_final_does_not_affect_interims() {
        assert_eq!(
            decide(MAX_INTERIMS - 1, false, false, Some(7), true, false),
            Decision::Post
        );
        assert_eq!(
            decide(MAX_INTERIMS, false, false, Some(7), true, false),
            Decision::Hold(HoldReason::BudgetSpent)
        );
    }

    #[test]
    fn a_final_of_an_earlier_turn_stays_and_the_new_one_is_its_own_bubble() {
        assert_eq!(
            decide(0, true, false, Some(7), false, true),
            Decision::PostNew
        );
        assert_eq!(
            decide(0, true, false, Some(7), false, false),
            Decision::Replace(7)
        );
    }
}
