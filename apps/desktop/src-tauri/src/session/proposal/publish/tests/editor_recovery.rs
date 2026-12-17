use super::*;
#[cfg(target_os = "macos")]
use native::editor::Blocker;

const TASK: &str = "open a new document on pages";

#[cfg(target_os = "macos")]
fn blocked(rt: &Runtime, spoken: bool, reviewed: bool, reason: Blocker) -> ProposalReply {
    let mut s = lock_session(rt);
    let id = s.begin_turn().unwrap();
    s.execution.in_flight = Some((id, tokio::spawn(async {}).abort_handle()));
    let mut scope = request(id);
    scope.voice_only = spoken;
    scope.voice_task = spoken;
    scope.contextual = !spoken;
    if reviewed {
        scope.kind = Some(Kind::Create);
    }
    let mut proposal = completed(Plan::CreateDocument {
        app: "Pages".into(),
        body: None,
    });
    proposal.blank = Some(Err(reason));
    let mut worker = pi::test_pause().0;
    worker.note = Some("Synthetic explanation".into());
    proposal.launch_waiter = Some(worker);
    drop(s);
    finish(rt, scope, TASK.into(), Ok(proposal)).unwrap()
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn denial_keeps_the_model_goal_without_launching_or_arming_a_write() {
    for (spoken, reviewed) in [(false, false), (false, true), (true, false)] {
        for reason in [
            Blocker::MacAccess {
                accessibility: true,
                input: true,
            },
            Blocker::MacAccess {
                accessibility: false,
                input: true,
            },
            Blocker::PagesAutomation,
            Blocker::EditorIdentity,
            Blocker::InputUnavailable,
        ] {
            let rt = build_runtime();
            let reply = blocked(&rt, spoken, reviewed, reason);
            assert_eq!(reply.automatic, None);
            let card = reply.review.unwrap();
            assert_eq!(card.kind, Kind::Create);
            assert_eq!(card.blocker, Some(reason));
            assert_eq!(card.target, "Pages");
            assert_eq!(card.explanation.as_deref(), Some("Synthetic explanation"));
            let mut s = lock_session(&rt);
            assert!(s.reviews.pending_action.is_none() && s.reviews.blank.is_none());
            assert_eq!(s.controller.state(), ControllerState::Idle);
            let pending = consent::take(&mut s, reply.id, TASK).unwrap();
            assert_eq!(pending.plan, reply.plan);
            assert_eq!(
                pending.launch_alternative,
                reason != Blocker::PagesAutomation
            );
            assert!(consent::take(&mut s, reply.id, TASK).is_err());
        }
    }
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn retry_and_open_only_are_mutually_exclusive_and_retire_on_change() {
    for mode in [
        "stop",
        "expired",
        "changed",
        "configuration",
        "resume",
        "open",
    ] {
        let rt = build_runtime();
        let reply = blocked(
            &rt,
            true,
            false,
            Blocker::MacAccess {
                accessibility: true,
                input: true,
            },
        );
        let mut s = lock_session(&rt);
        match mode {
            "stop" => s.stop_all(),
            "expired" => s.reviews.consent.as_mut().unwrap().until = Instant::now(),
            "changed" => {
                assert!(
                    document::accept_launch_only(&mut s, reply.id, Some("another task")).is_err()
                )
            }
            "configuration" => s.settings = Arc::new(Settings::default()),
            "resume" => assert!(consent::take(&mut s, reply.id, TASK).is_ok()),
            _ => {}
        }
        assert_eq!(
            document::accept_launch_only(&mut s, reply.id, Some(TASK)).is_ok(),
            mode == "open"
        );
        assert!(document::accept_launch_only(&mut s, reply.id, Some(TASK)).is_err());
        assert!(consent::take(&mut s, reply.id, TASK).is_err());
        assert_eq!(s.reviews.pending_action.is_some(), mode == "open");
        assert!(s.reviews.blank.is_none());
    }
}

#[test]
fn approval_for_creation_alone_does_not_authorize_launch_only() {
    let mut s = Session::new();
    let id = s.begin_turn().unwrap();
    let plan = Plan::CreateDocument {
        app: "Pages".into(),
        body: None,
    };
    let card = consent::stage(&mut s, id, TASK, &plan, Kind::Create, None).unwrap();
    assert_eq!(card.blocker, None);
    assert!(document::accept_launch_only(&mut s, id, Some(TASK)).is_err());
    assert!(s.reviews.pending_action.is_none());
}
