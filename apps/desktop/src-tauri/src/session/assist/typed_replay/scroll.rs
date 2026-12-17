//! Exercise proposal validation, the normal turn and controller, and
//! independent state reads. Neither keyboard nor wheel events are posted.
use super::*;
use window_task::Task;

#[cfg(debug_assertions)]
mod live;

const GOAL: &str = "Keep scrolling down the list until the last section is visible.";
const BAR: &str = "bar";

fn list(position: f64) -> Trial {
    let mut trial = Trial::new();
    let obs = &mut trial.desktop.backend.observations[1];
    obs.window.app_name = "Document Library".into();
    obs.elements.push(UiElement {
        id: BAR.into(),
        role: "ScrollBar".into(),
        enabled: true,
        label: "Document".into(),
        bounds: Rect {
            x: -222.,
            y: 90.,
            width: 12.,
            height: 300.,
        },
        value: None,
    });
    trial
        .desktop
        .state
        .entry(Scope::from(&obs.window))
        .or_default()
        .values
        .insert(BAR.into(), position);
    trial.choose(1);
    trial
}

fn value(trial: &Trial) -> f64 {
    let w = &trial.desktop.backend.observations[1].window;
    trial.desktop.state[&Scope::from(w)].values[BAR]
}

fn down() -> WindowTool {
    WindowTool::ScrollDown {
        element_id: BAR.into(),
    }
}

fn next(trial: &Trial) -> Task {
    next_for(trial, GOAL)
}

fn next_for(trial: &Trial, goal: &str) -> Task {
    let mut s = lock_session(&trial.rt);
    assert!(s.next_ready());
    let turn = s.execution.active_id;
    let task = s.take_next(turn, goal).unwrap();
    assert!(s.take_next(turn, goal).is_err());
    assert!(task.check_takeover(Some(0)).is_err());
    task
}

fn scroll(
    trial: &mut Trial,
    task: Option<Task>,
    last: bool,
    interrupt: InterruptAt,
) -> Answer<String> {
    let tool = down();
    let proposal = if last {
        Plan::WindowAction { tool }
    } else {
        Plan::WindowStep { tool }
    };
    let reply = trial.propose(GOAL, proposal, task)?;
    assert_eq!(reply.more_steps, !last);
    trial.perform(reply, interrupt)
}

#[tokio::test]
async fn ten_steps_require_ten_distinct_single_use_receipts_and_a_terminal_action() {
    let mut trial = list(0.);
    let windows = trial.desktop.windows();
    for step in 1..=10 {
        let prior = (step > 1).then(|| next(&trial));
        if let Some(task) = &prior {
            assert!(task.prompt().contains(GOAL));
            assert!(task.prompt().contains("same direction"));
            let more = Plan::WindowStep { tool: down() };
            assert_eq!(task.allow(&more).is_ok(), step < 10);
            for tool in [
                WindowTool::ScrollUp {
                    element_id: BAR.into(),
                },
                WindowTool::ScrollDown {
                    element_id: "other".into(),
                },
                WindowTool::Press {
                    element_id: BAR.into(),
                },
            ] {
                assert!(task.allow(&Plan::WindowAction { tool }).is_err());
            }
        }
        let receipt = scroll(&mut trial, prior, step == 10, InterruptAt::None).unwrap();
        assert!(receipt.starts_with("Verified downward movement."));
        assert_eq!(receipt.contains("I stopped after scrolling"), step == 10);
        assert_eq!(value(&trial), step as f64 * 10.);
        assert_eq!(trial.desktop.issued.len(), step);
        assert!(trial.desktop.issued.windows(2).all(|ids| ids[0] < ids[1]));
        assert_eq!(trial.desktop.windows(), windows);
        let s = lock_session(&trial.rt);
        assert_eq!(s.controller_status(), ("idle", None));
        assert_eq!(s.next_ready(), step < 10);
    }
}

#[tokio::test]
async fn stale_position_or_changed_object_blocks_the_next_and_final_scroll() {
    for last in [true, false] {
        for change in 0..6 {
            let mut trial = list(10.);
            scroll(&mut trial, None, false, InterruptAt::None).unwrap();
            let task = next(&trial);
            let frame = &mut trial.desktop.backend.observations[1];
            let position = trial
                .desktop
                .state
                .get_mut(&Scope::from(&frame.window))
                .unwrap()
                .values
                .get_mut(BAR)
                .unwrap();
            match change {
                0 => *position = 10.,
                1 => *position = 20.01, // inside readback tolerance, not the observed position
                2 => frame.elements[0].label = "Other".into(),
                3 => frame.elements[0].bounds.y += 1.,
                4 => frame.window.bounds.width += 10.,
                _ => frame.window.title.push('!'),
            }
            let prior = value(&trial);
            assert!(scroll(&mut trial, Some(task), last, InterruptAt::None).is_err());
            assert_eq!(trial.desktop.issued.len(), 1);
            assert_eq!(value(&trial), prior);
            assert!(!lock_session(&trial.rt).next_ready());
        }
    }
}

#[tokio::test]
async fn edge_interrupt_missing_receipt_and_late_stop_cannot_resume_the_scroll() {
    let mut at_end = list(97.);
    scroll(&mut at_end, None, false, InterruptAt::None).unwrap();
    assert_eq!(value(&at_end), 100.);
    assert!(next(&at_end)
        .allow(&Plan::WindowAction { tool: down() })
        .is_err());
    assert_eq!(at_end.desktop.issued.len(), 1);

    for (lost, when, count) in [
        (false, InterruptAt::Preview, 1),
        (true, InterruptAt::None, 2),
        (false, InterruptAt::AwaitingReceipt, 2),
        (false, InterruptAt::TakeoverAfterWrite, 2),
        (false, InterruptAt::ScopeLost, 1),
    ] {
        let mut trial = list(0.);
        scroll(&mut trial, None, false, InterruptAt::None).unwrap();
        let task = next(&trial);
        trial.desktop.lose_readback = lost;
        assert!(scroll(&mut trial, Some(task), false, when).is_err());
        assert_eq!(trial.desktop.issued.len(), count);
        let s = lock_session(&trial.rt);
        assert_eq!(s.controller_status().1.is_some(), lost);
        assert!(!s.next_ready());
    }
}

#[tokio::test]
async fn an_intervening_resize_cannot_reopen_a_previously_visited_bar() {
    let mut trial = list(0.);
    scroll(&mut trial, None, false, InterruptAt::None).unwrap();
    let prior = next(&trial);
    let reply = trial
        .propose(
            GOAL,
            Plan::WindowStep {
                tool: WindowTool::Wider { app: None },
            },
            Some(prior),
        )
        .unwrap();
    trial.perform(reply, InterruptAt::None).unwrap();
    let task = next(&trial);
    assert!(task.allow(&Plan::WindowAction { tool: down() }).is_err());
    assert_eq!(value(&trial), 10.);
    assert_eq!(trial.desktop.issued.len(), 2);
}

#[tokio::test]
async fn four_upward_steps_reveal_a_new_row_for_a_separate_selection() {
    let goal = "Scroll up until the workshop notes appear, then select them.";
    let mut trial = list(80.);
    let selected = Scope::from(&trial.desktop.windows()[1]);
    for step in 1..=4 {
        let prior = (step > 1).then(|| next_for(&trial, goal));
        let plan = Plan::WindowStep {
            tool: WindowTool::ScrollUp {
                element_id: BAR.into(),
            },
        };
        let reply = trial.propose(goal, plan, prior).unwrap();
        assert!(reply.more_steps);
        trial.perform(reply, InterruptAt::None).unwrap();
        assert_eq!(value(&trial), 80. - 10. * step as f64);
        assert!(trial.desktop.state[&selected].selected.is_none());
    }
    let task = next_for(&trial, goal);
    let pane = &mut trial.desktop.backend.observations[1];
    let plan = Plan::WindowAction {
        tool: WindowTool::SelectRow {
            element_id: "71".into(),
        },
    };
    assert!(agent::validate_with_context(plan.clone(), Some(pane), None, false).is_err());
    pane.elements.push(UiElement {
        id: "71".into(),
        role: "AXRow".into(),
        label: "Workshop notes".into(),
        enabled: true,
        value: None,
        bounds: Rect {
            x: -740.,
            y: 135.,
            width: 310.,
            height: 20.,
        },
    });
    let reply = trial.propose(goal, plan, Some(task)).unwrap();
    assert!(!reply.more_steps);
    trial.perform(reply, InterruptAt::None).unwrap();
    assert_eq!(
        trial.desktop.state[&selected].selected.as_deref(),
        Some("71")
    );
    assert_eq!(value(&trial), 40.);
    assert_eq!(trial.desktop.issued.len(), 5);
    assert!(!lock_session(&trial.rt).next_ready());
}
