use super::*;
use crate::{buffer, Rect, Scroll, WindowInfo};
use skydive_controller::{Controller, Decision, Mode, View};

#[derive(Clone, Copy, Debug)]
enum Case {
    Tab,
    Disclosure,
    Scroll,
    Press,
    FocusField,
    PressKey,
    TypeText,
    ClickPoint,
    RightClickPoint,
    DragPoint,
    Edit,
    Row,
    Resize,
}
const CASES: [Case; 13] = [
    Case::Tab,
    Case::Disclosure,
    Case::Scroll,
    Case::Press,
    Case::FocusField,
    Case::PressKey,
    Case::TypeText,
    Case::ClickPoint,
    Case::RightClickPoint,
    Case::DragPoint,
    Case::Edit,
    Case::Row,
    Case::Resize,
];

const SCOPE: Scope = Scope { id: 7, pid: 8 };
fn fixture_state(fake: &mut FakeDesktop) -> &mut FakeWindow {
    fake.state.entry(SCOPE).or_default()
}

fn setup(case: Case) -> (FakeDesktop, SemanticOp) {
    let bounds = Rect {
        x: 0.,
        y: 0.,
        width: 720.,
        height: 480.,
    };
    let window = WindowInfo {
        id: 7,
        pid: 8,
        app_name: "Example".into(),
        title: "Test".into(),
        is_focused: true,
        bounds,
    };
    let item = UiElement {
        id: if matches!(case, Case::Edit) {
            "9"
        } else {
            "42"
        }
        .into(),
        label: "Layout".into(),
        role: match case {
            Case::Tab => "TabItem",
            Case::Disclosure => "AXDisclosureTriangle",
            Case::Press => "Button",
            Case::FocusField => "AXTextField",
            Case::Scroll => "ScrollBar",
            Case::Edit => "DraftBuffer",
            Case::Row => "AXRow",
            Case::Resize
            | Case::PressKey
            | Case::TypeText
            | Case::ClickPoint
            | Case::RightClickPoint
            | Case::DragPoint => "Window",
        }
        .into(),
        value: None,
        enabled: true,
        bounds: Rect {
            width: 16.,
            ..bounds
        },
    };
    let mut fake = FakeDesktop::default();
    fixture_state(&mut fake).values.insert(item.id.clone(), 0.);
    fake.backend.observations.push(WindowObservation {
        window: window.clone(),
        revision: 1,
        elements: vec![item.clone()],
        cursor: None,
        captured_at_ms: 1,
        semantic_available: true,
    });
    let op = match case {
        Case::Tab | Case::Disclosure => SemanticOp::InvokeElement {
            element_id: item.id,
            role: item.role,
            label: item.label,
            bounds: item.bounds,
            before_state: 0,
        },
        Case::Press => SemanticOp::Press(item),
        Case::FocusField => SemanticOp::FocusField(item),
        Case::PressKey => SemanticOp::PressKey(crate::keys::KeyPress::parse("space", &[]).unwrap()),
        Case::TypeText => {
            SemanticOp::TypeText(crate::input::TextInput::parse("hello world", true).unwrap())
        }
        Case::ClickPoint => {
            SemanticOp::ClickPoint(crate::input::PointClick::parse(500, 300, false).unwrap())
        }
        Case::RightClickPoint => {
            SemanticOp::RightClickPoint(crate::input::RightClick::parse(500, 300).unwrap())
        }
        Case::DragPoint => {
            SemanticOp::DragPoint(crate::input::PointDrag::parse(250, 300, 650, 300).unwrap())
        }
        Case::Scroll => SemanticOp::Scroll(Scroll {
            element: item,
            down: true,
            before: 0.,
            min: 0.,
            max: 100.,
        }),
        Case::Resize => SemanticOp::Resize { width: 800 },
        Case::Row => SemanticOp::SelectRow {
            name: item.label,
            bounds: item.bounds,
            binding: 42,
        },
        Case::Edit => {
            let state = buffer::Snapshot {
                document: 9,
                text: "old text".encode_utf16().collect(),
                selection: (0, 3),
                bounds: item.bounds,
            };
            fixture_state(&mut fake)
                .buffers
                .insert(9, (state.text.clone(), state.selection));
            SemanticOp::Edit(
                buffer::Edit::bind(&window, state, buffer::Mode::ReplaceSelection, "new 🪂")
                    .unwrap(),
            )
        }
    };
    (fake, op)
}

fn issue(
    c: &mut Controller,
    fake: &FakeDesktop,
    op: SemanticOp,
) -> (ActionPermit<SemanticAction>, View) {
    let frame = &fake.backend.observations[0];
    let view = View {
        window: frame.window.id,
        revision: frame.revision,
        target: 8,
    };
    let ticket = c
        .arm_action(
            frame.revision,
            Mode::Act,
            view,
            1,
            SemanticAction {
                window: frame.window.clone(),
                op,
            },
        )
        .unwrap();
    (c.authorize(ticket, view).unwrap(), view)
}

#[test]
fn every_primitive_rejects_stop_stale_scope_stale_revision_and_changed_targets() {
    for case in CASES {
        for change in 0..6 {
            let (mut fake, op) = setup(case);
            let (permit, _) = issue(&mut Controller::default(), &fake, op);
            let frame = &mut fake.backend.observations[0];
            match change {
                0 => fake.backend.escape = true,
                1 => frame.window.pid += 1,
                2 => frame.revision += 1,
                3 => frame.window.is_focused = false,
                4 => frame.elements.push(crate::privacy::marker(&frame.window)),
                _ => match case {
                    Case::Edit => fixture_state(&mut fake).buffers.get_mut(&9).unwrap().1 = (1, 2),
                    Case::Resize
                    | Case::PressKey
                    | Case::TypeText
                    | Case::ClickPoint
                    | Case::RightClickPoint
                    | Case::DragPoint => frame.window.bounds.x += 10.,
                    _ => frame.elements[0].id = "replacement".into(),
                },
            }
            assert!(
                fake.execute(permit).is_err() && fake.issued.is_empty(),
                "{case:?}/{change}"
            );
        }
    }
}

#[test]
fn each_receipt_requires_new_evidence_even_if_stop_arrives_after_dispatch() {
    for case in CASES {
        for change in 0..4 {
            let (mut fake, op) = setup(case);
            let mut c = Controller::default();
            let (permit, view) = issue(&mut c, &fake, op);
            let read = fake
                .dispatch(permit, |f| {
                    c.cancel_through(1);
                    let frame = &mut f.backend.observations[0];
                    match change {
                        0 => f.lose_readback = true,
                        1 => frame.window.pid += 1,
                        2 => match case {
                            Case::Resize
                            | Case::PressKey
                            | Case::TypeText
                            | Case::ClickPoint
                            | Case::RightClickPoint
                            | Case::DragPoint => frame.window.bounds.height += 1.,
                            Case::Edit => fixture_state(f).buffers.get_mut(&9).unwrap().0.clear(),
                            _ => frame.elements[0].id = "replaced".into(),
                        },
                        _ => {}
                    }
                })
                .unwrap();
            assert_eq!(fake.issued, [1]);
            let after = View {
                revision: fake.backend.observations[0].revision,
                ..view
            };
            let result = c.observe(1, after, read);
            if change == 3 {
                assert_eq!(result, Decision::Verified, "{case:?}");
            } else {
                assert_eq!(result, Decision::Unknown, "{case:?}/{change}");
                assert!(!c.arm(2, Mode::Act, after, 1));
                assert_eq!(c.dispatch(1, view), Decision::Pending);
            }
        }
    }
}

#[test]
fn duplicated_names_and_unchanged_selection_do_not_issue_while_wrong_readback_mismatches() {
    for case in [Case::Row, Case::Press, Case::Tab, Case::Disclosure] {
        let (mut fake, op) = setup(case);
        let frame = &mut fake.backend.observations[0];
        let mut other = frame.elements[0].clone();
        other.id = "different".into();
        other.label.make_ascii_lowercase();
        frame.elements.push(other);
        let (permit, _) = issue(&mut Controller::default(), &fake, op);
        assert!(fake.execute(permit).is_err() && fake.issued.is_empty());
    }
    let (mut fake, op) = setup(Case::Row);
    fixture_state(&mut fake).selected = Some("42".into());
    let (permit, _) = issue(&mut Controller::default(), &fake, op.clone());
    assert!(fake.execute(permit).is_err() && fake.issued.is_empty());
    fixture_state(&mut fake).selected = None;
    let mut c = Controller::default();
    let (permit, view) = issue(&mut c, &fake, op);
    let read = fake
        .dispatch(permit, |f| fixture_state(f).selected = Some("other".into()))
        .unwrap();
    assert_eq!(
        c.observe(
            1,
            View {
                revision: 2,
                ..view
            },
            read
        ),
        if cfg!(windows) {
            Decision::Unknown
        } else {
            Decision::Mismatch
        }
    );
}

#[test]
fn undo_is_a_separate_permit_and_rejects_intervening_edits() {
    for case in [Case::Edit, Case::Resize, Case::Disclosure] {
        for changed in [true, false] {
            let (mut fake, op) = setup(case);
            let inverse = match op.clone() {
                SemanticOp::Edit(edit) => SemanticOp::Edit(edit.inverse()),
                SemanticOp::Resize { .. } => SemanticOp::Resize { width: 720 },
                mut toggle => {
                    if let SemanticOp::InvokeElement { before_state, .. } = &mut toggle {
                        *before_state = 1;
                    }
                    toggle
                }
            };
            let original = fixture_state(&mut fake).buffers.clone();
            let mut c = Controller::default();
            let (permit, view) = issue(&mut c, &fake, op);
            let read = fake.execute(permit).unwrap();
            assert_eq!(
                c.observe(
                    1,
                    View {
                        revision: 2,
                        ..view
                    },
                    read
                ),
                Decision::Verified
            );
            assert_eq!(fake.issued, [1]);
            let (undo, view) = issue(&mut c, &fake, inverse);
            if changed {
                match case {
                    Case::Edit => fixture_state(&mut fake).buffers.get_mut(&9).unwrap().0[0] = 42,
                    Case::Resize => fake.backend.observations[0].window.bounds.width += 1.,
                    _ => *fixture_state(&mut fake).values.get_mut("42").unwrap() = 0.,
                }
                assert!(fake.execute(undo).is_err());
                assert_eq!(fake.issued, [1]);
            } else {
                let read = fake.execute(undo).unwrap();
                assert_eq!(
                    c.observe(
                        2,
                        View {
                            revision: 3,
                            ..view
                        },
                        read
                    ),
                    Decision::Verified
                );
                assert_eq!(fake.issued, [1, 2]);
                assert_eq!(fake.backend.observations[0].window.bounds.width, 720.);
                if matches!(case, Case::Disclosure) {
                    assert_eq!(fixture_state(&mut fake).values["42"], 0.);
                }
                if let Some((text, _)) = original.get(&9) {
                    assert_eq!(&fixture_state(&mut fake).buffers[&9].0, text);
                }
            }
        }
    }
}

#[test]
fn only_current_scoped_pixels_and_cursor_survive_until_dispatch() {
    use crate::{DisplaySurface, Point, UserPriorityMonitor};
    let (mut fake, op) = setup(Case::Resize);
    let scope = Scope::from(&fake.backend.observations[0].window);
    fake.backend.observations[0].cursor = Some(Point { x: 800., y: 50. });
    assert_eq!(fake.cursor(), None);
    fake.backend.observations[0].cursor = Some(Point { x: 300., y: 50. });
    assert_eq!(fake.cursor(), Some(Point { x: 300., y: 50. }));
    let jpeg = crate::grounding::encode(&vec![70; 48 * 32 * 3], 48, 32).unwrap();
    assert!(fake.capture(scope).is_err());
    fake.bind_frame(scope, jpeg.clone()).unwrap();
    assert_eq!(
        fake.capture(scope).unwrap(),
        crate::encode_jpeg_data_url(&jpeg)
    );
    assert!(fake.capture_frame(scope).unwrap().digest.is_some());
    assert!(fake.capture(Scope { pid: 90, ..scope }).is_err());
    let duplicate = fake.backend.observations[0].clone();
    fake.backend.observations.push(duplicate);
    assert!(fake.capture(scope).is_err());
    assert!(fake.cursor().is_none());
    fake.backend.observations.pop();
    let (permit, _) = issue(&mut Controller::default(), &fake, op);
    assert_eq!(fake.execute(permit), Ok(Some(1)));
    assert!(fake.capture(scope).is_err());
    fake.bind_frame(scope, jpeg.clone()).unwrap();
    assert!(fake.bind_frame(scope, vec![0; 64]).is_err());
    assert!(fake.capture(scope).is_err());
    fake.backend.observations[0].window.title = "Password".into();
    assert!(fake.bind_frame(scope, jpeg).is_err());
    fake.backend.escape = true;
    assert!(fake.escape_down());
}

#[test]
fn a_replaced_document_or_an_unconfirmed_press_never_settles_as_success() {
    for late in [false, true] {
        let (mut fake, op) = setup(Case::Edit);

        let (permit, _) = issue(&mut Controller::default(), &fake, op);
        let replace = |f: &mut FakeDesktop| {
            f.backend.observations[0].elements[0].id = "10".into();
            let state = fixture_state(f);
            state.buffers.insert(10, state.buffers[&9].clone());
        };
        if late {
            assert_eq!(fake.dispatch(permit, replace), Ok(None));
        } else {
            replace(&mut fake);
            assert!(fake.execute(permit).is_err() && fake.issued.is_empty());
        }
    }
    for case in [Case::Press, Case::Disclosure, Case::Tab] {
        let (mut fake, op) = setup(case);
        let (permit, _) = issue(&mut Controller::default(), &fake, op);
        assert_eq!(
            fake.dispatch(permit, |f| *fixture_state(f)
                .values
                .get_mut("42")
                .unwrap() = 0.),
            Ok(None)
        );
    }
}

#[test]
fn matching_ids_in_a_bystander_window_never_inherit_an_effect() {
    for case in CASES {
        let (mut fake, op) = setup(case);
        let mut other = fake.backend.observations[0].clone();
        other.window.id += 1;
        other.window.is_focused = false;
        let other_scope = Scope::from(&other.window);
        let original = fake.state[&SCOPE].clone();
        fake.state.insert(other_scope, original.clone());
        fake.backend.observations.push(other.clone());
        let (permit, _) = issue(&mut Controller::default(), &fake, op);
        assert_eq!(fake.execute(permit), Ok(Some(1)));
        assert_eq!(fake.state[&other_scope], original);
        assert_eq!(fake.backend.observations[1], other);
    }
}
