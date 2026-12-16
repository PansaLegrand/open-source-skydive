//! Whole-request routing. No model or window text can grant a permit.
//! Only structured proposals can propose an app. Historical grammars are test fixtures.
use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Goal {
    OpenApp {
        app: String,
    },
    CreateDocument {
        app: String,
    },
    #[serde(skip)]
    #[cfg(test)]
    LocalFile(copies::Request),
    ExistingDocument,
    NeedApp,
    Explain,
    Compound,
    Stop,
    LocalControl,
    Other,
}

const UNSAFE: &str = "Please name one installed app without a path or extra instructions.";

fn app_name(input: &str) -> Answer<String> {
    if input.is_empty()
        || input.contains(['/', '\\', ':', '?', '!', ','])
        || input.split_whitespace().any(|w| {
            matches!(
                w.to_ascii_lowercase().as_str(),
                "and"
                    | "then"
                    | "or"
                    | "except"
                    | "also"
                    | "instead"
                    | "but"
                    | "don't"
                    | "not"
                    | "wait"
                    | "send"
                    | "share"
                    | "publish"
                    | "email"
                    | "save"
            )
        })
    {
        return Err(UNSAFE);
    }
    launcher::validate_name(input).map_err(|_| UNSAFE)
}

#[cfg(test)]
fn normal(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
fn restricted_action(word: &str) -> bool {
    matches!(
        word,
        "send" | "email" | "publish" | "share" | "upload" | "delete" | "overwrite" | "save"
    )
}

#[cfg(test)]
fn launch_verb(word: &str) -> bool {
    matches!(word, "open" | "start" | "launch" | "ouvre")
}

#[cfg(test)]
fn document_verb(word: &str) -> bool {
    launch_verb(word) || matches!(word, "new" | "make" | "create" | "crée" | "creer" | "créer")
}

#[cfg(test)]
pub(super) fn action_verb(word: &str) -> bool {
    restricted_action(word)
        || document_verb(word)
        || matches!(
            word,
            "select"
                | "toggle"
                | "switch"
                | "wider"
                | "widen"
                | "narrower"
                | "narrow"
                | "undo"
                | "click"
        )
}

#[cfg(test)]
fn document_noun(word: &str) -> bool {
    matches!(
        word,
        "doc" | "document" | "file" | "spreadsheet" | "presentation" | "fichier"
    )
}

// A document noun can modify a tool noun. Match the entire object so a
// filename, location or further instruction can never be dropped.
#[cfg(test)]
fn tool_name(object: &[&str]) -> bool {
    match object {
        [kind, "browser" | "editor" | "explorer" | "manager" | "reader" | "viewer"] => {
            document_noun(kind)
        }
        ["explorateur" | "gestionnaire" | "lecteur", "de", "fichiers" | "documents"] => true,
        _ => false,
    }
}

#[cfg(test)]
fn references_item(word: &str) -> bool {
    const REFERENCES: &[&str] = &[
        "my",
        "existing",
        "recent",
        "previous",
        "that",
        "this",
        "it",
        "mon",
        "ma",
        "mes",
        "ce",
        "cette",
        "fichiers",
        "documents",
        "files",
    ];
    const EXTENSIONS: &[&str] = &[
        "pdf", "doc", "docx", "odt", "pages", "txt", "rtf", "xls", "xlsx", "numbers", "ppt",
        "pptx", "key",
    ];
    REFERENCES.contains(&word)
        || (!word.contains(['/', '\\', ':'])
            && word
                .rsplit_once('.')
                .is_some_and(|(_, ext)| EXTENSIONS.contains(&ext)))
}

pub(crate) fn display_name(name: &str) -> String {
    if name.chars().any(char::is_uppercase) {
        return name.to_owned();
    }
    let mut chars = name.chars();
    if let Some(first) = chars.next() {
        format!("{}{}", first.to_uppercase(), chars.as_str())
    } else {
        String::new()
    }
}

impl Goal {
    #[cfg(test)]
    pub(crate) fn from_final(input: &str) -> Answer<Self> {
        use Goal::*;
        if input.trim().is_empty() || input.len() > 4096 || input.chars().any(char::is_control) {
            return Err(UNSAFE);
        }
        if let Some(request) = copies::parse(input) {
            return request.map(LocalFile);
        }
        let phrase = normal(input.trim().trim_end_matches(['.', '!', '?']));
        let phrase = {
            let lower_check = phrase.to_ascii_lowercase();
            if let Some(idx) = lower_check
                .strip_suffix(", please")
                .or_else(|| lower_check.strip_suffix(" please"))
                .map(str::len)
                .filter(|&len| len > 0)
            {
                normal(phrase[..idx].trim_end_matches(','))
            } else {
                phrase
            }
        };
        let lower = phrase.to_ascii_lowercase();
        let words = lower.split_whitespace().collect::<Vec<_>>();
        if matches!(
            lower.as_str(),
            "stop" | "cancel" | "pause" | "wait" | "hold on"
        ) {
            return Ok(Stop);
        }
        let instruction = lower.strip_prefix("please ").unwrap_or(&lower);
        let instruction = [
            "actually, ",
            "actually ",
            "please ",
            "can you ",
            "could you ",
            "would you ",
        ]
        .iter()
        .find_map(|p| instruction.strip_prefix(p))
        .unwrap_or(instruction);
        let raw = &phrase[lower.len() - instruction.len()..];
        let start = words.len() - instruction.split_whitespace().count();
        let Some((&verb, object)) = words[start..].split_first() else {
            return Err(UNSAFE);
        };
        let creating = document_verb(verb);
        // Only an explicit verb can invoke a local operation. Keep the
        // strict object grammar for those requests, including malformed ones.
        let local = super::assist::legacy_accepts(input);
        let lookup = matches!(
            verb,
            "find" | "show" | "point" | "locate" | "highlight" | "circle"
        );
        let command = action_verb(verb) || (local && !lookup);
        // A named control in a request for directions is not a command to
        // pause the session. Scope this exception to unambiguous UI nouns.
        if (lookup || matches!(verb, "where" | "what" | "why" | "how"))
            && matches!(
                words.last(),
                Some(&("button" | "menu" | "checkbox" | "toolbar" | "tab"))
            )
            && !words.iter().any(|w| matches!(*w, "then" | "and" | "puis"))
        {
            return Ok(Other);
        }
        if words.iter().any(|w| {
            let word = w.trim_matches([',', '.', ';']);
            matches!(
                word,
                "don't" | "don’t" | "never" | "cancel" | "stop" | "pause" | "ne" | "pas" | "jamais"
            ) || (word == "wait" && !local)
                || (matches!(word, "no" | "not" | "instead" | "except")
                    && (command || matches!(verb.trim_end_matches(','), "no" | "not" | "do")))
        }) {
            return Ok(Stop);
        }
        let how = [
            "how do ",
            "how can ",
            "how to ",
            "where can ",
            "where is ",
            "tell me how ",
            "help me understand ",
            "show me how ",
            "explain ",
            "comment ",
        ]
        .iter()
        .any(|p| instruction.starts_with(p));
        let document = words.iter().position(|w| document_noun(w));
        if how {
            return Ok(if document.is_some() { Explain } else { Other });
        }
        // An action word in a question or UI label is not an instruction.
        // Keep explicit second steps blocked even after a read-only request.
        if (lookup
            && words.windows(2).any(|pair| {
                matches!(pair[0], "and" | "then" | "et" | "puis" | "ensuite")
                    && action_verb(pair[1])
            }))
            || (command
                && words.iter().any(|w| {
                    let word = w.trim_matches([',', '.', ';']);
                    // Assist admits a conjunction only inside a single exact
                    // toggle label. Never split it or discard part of the label.
                    (word == "and" && !(local && verb == "toggle"))
                        || matches!(
                            word,
                            "then" | "also" | "but" | "or" | "et" | "ou" | "puis" | "ensuite"
                        )
                        || restricted_action(word)
                }))
        {
            return Ok(Compound);
        }
        if local {
            return Ok(LocalControl);
        }
        let new = words
            .iter()
            .any(|w| matches!(*w, "new" | "blank" | "nouveau" | "vierge"))
            || instruction.starts_with("create ")
            || instruction.starts_with("make ");
        if let Some(noun) = document.filter(|_| creating && new) {
            // Bound the application slot to a whole phrase. Unknown templates,
            // destinations and existing documents must never be discarded.
            if noun <= start {
                return Ok(NeedApp);
            }
            let left = &words[(start + 1)..noun];
            let is_modifier = |s: &&str| {
                matches!(
                    *s,
                    "a" | "an" | "the" | "new" | "blank" | "un" | "nouveau" | "vierge"
                )
            };
            let suffix = &words[noun + 1..];
            let candidate = if left.iter().all(is_modifier) && !suffix.is_empty() {
                let offset = usize::from(matches!(
                    suffix[0],
                    "in" | "using" | "with" | "dans" | "avec"
                ));
                let name = suffix[offset..].join(" ");
                if name.is_empty() || (offset == 0 && !instruction.starts_with("ouvre ")) {
                    return Ok(NeedApp);
                }
                &phrase[phrase.len() - name.len()..]
            } else if suffix.is_empty() {
                let skip = left.iter().take_while(|w| is_modifier(w)).count();
                let count = left.len() - skip;
                if count == 0 {
                    return Ok(NeedApp);
                }
                let before = raw.rsplit_once(' ').ok_or(UNSAFE)?.0;
                &before[before.len() - left[skip..].join(" ").len()..]
            } else {
                return Ok(NeedApp);
            };
            return Ok(CreateDocument {
                app: app_name(candidate)?,
            });
        }
        if creating
            && !tool_name(object)
            && !matches!(
                object.join(" ").as_str(),
                "browser" | "web browser" | "my browser" | "default browser"
            )
            && (document.is_some() || object.iter().any(|w| references_item(w)))
        {
            return Ok(ExistingDocument);
        }
        if launch_verb(verb) && object.starts_with(&["a", "new"]) {
            // Missing or misheard object noun, e.g. "a new dock in pages".
            // Neither guess the document nor try a launch with the whole phrase.
            return Ok(NeedApp);
        }
        if launch_verb(verb) && !object.is_empty() {
            if input.trim_end().ends_with('?')
                && !lower.starts_with("can you ")
                && !lower.starts_with("could you ")
            {
                return Ok(Explain);
            }
            return Ok(OpenApp {
                app: app_name(raw.split_once(' ').ok_or(UNSAFE)?.1)?,
            });
        }
        Ok(Other)
    }

    pub(crate) fn validated(self) -> Answer<Self> {
        match self {
            Self::CreateDocument { app } => Ok(Self::CreateDocument {
                app: app_name(app.trim())?,
            }),
            Self::OpenApp { app } => Ok(Self::OpenApp {
                app: app_name(app.trim())?,
            }),
            _ => Err("Unsupported model goal."),
        }
    }
}

#[derive(Clone, Serialize, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Legacy speech replay variants are only constructed by test fixtures"
    )
)]
pub enum Route {
    Launch {
        app: String,
    },
    Offer {
        app: String,
        id: u64,
    },
    Document {
        id: u64,
        from: String,
        to: String,
        title: Option<String>,
    },
    Reply {
        message: String,
    },
    Control,
    Target {
        app: String,
        id: u64,
    },
    Permission {
        permission: &'static str,
    },
    Stop,
    Ask,
}

#[cfg(test)]
fn reply(message: impl Into<String>) -> Route {
    Route::Reply {
        message: message.into(),
    }
}

impl Session {
    #[cfg(test)]
    fn decide(&mut self, goal: Goal, installed: bool, expected_turn: u64) -> Answer<Route> {
        if !self.current(expected_turn) {
            return Err("Request superseded.");
        }
        let llm_typed = self.settings.ready() && self.handsfree.is_none();
        match goal {
            Goal::Stop => Ok(Route::Stop),
            Goal::Compound if llm_typed => Ok(Route::Ask),
            Goal::Compound => Ok(reply(
                "Ask for one step at a time. Nothing was sent or changed."
            )),
            // A final ambiguous request may be interpreted by the configured
            // planner. Hands-free speech still uses the explicit disclosure card.
            Goal::NeedApp if self.settings.ready() => Ok(Route::Ask),
            Goal::NeedApp => Ok(reply(
                "Please repeat the request with the word “document” and the app name. For a saved file, try “Create a blank Word document”."
            )),
            Goal::ExistingDocument if llm_typed => Ok(Route::Ask),
            Goal::ExistingDocument => Ok(reply(
                "Open the existing document in its app first. I haven’t created or changed anything."
            )),
            Goal::Explain if self.settings.ready() => Ok(Route::Ask),
            Goal::Explain => Ok(reply(
                "To open an app, type “open” followed by its name. In the app, use File → Open for an existing file or File → New for a blank document. I haven’t opened anything."
            )),
            Goal::Other => Ok(Route::Ask),
            Goal::LocalControl => Ok(Route::Control),
            Goal::LocalFile(request) => self.offer_copy(request),
            Goal::OpenApp { .. } | Goal::CreateDocument { .. } if !installed && llm_typed => {
                Ok(Route::Ask)
            }
            Goal::OpenApp { app } | Goal::CreateDocument { app } if !installed => Ok(reply(format!(
                "I couldn’t find one installed app called {}. Check the app name, or connect a planner in Settings for natural requests. Nothing was opened.",
                display_name(&app)
            ))),
            Goal::OpenApp { app } => Ok(Route::Launch { app }),
            Goal::CreateDocument { app } => super::document::route(self, app),
        }
    }
}

#[cfg(test)]
fn explicit_unsafe_launch(input: &str) -> bool {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > 4096 || trimmed.chars().any(char::is_control) {
        return true;
    }
    let first = trimmed
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !launch_verb(&first) {
        return false;
    }
    trimmed.contains(['/', '\\'])
        || trimmed.contains("..")
        || trimmed.contains("://")
        || trimmed.contains(launcher::REPORTS_REQUEST)
        || trimmed
            .split_whitespace()
            .skip(1)
            .any(|w| w.starts_with('-'))
}

// Speech is held for an explicit sharing decision. No local intent inference.
pub(super) fn speech_route(text: &str) -> Answer<Route> {
    if text.trim().is_empty() || text.len() > 16384 {
        return Err("Invalid transcript.");
    }
    Ok(if interrupt(text) {
        Route::Stop
    } else {
        Route::Ask
    })
}

pub(super) fn interrupt(text: &str) -> bool {
    matches!(
        text.trim()
            .trim_end_matches(['.', '!', '?'])
            .to_ascii_lowercase()
            .as_str(),
        "stop" | "cancel" | "pause" | "wait" | "hold on" | "please stop"
    )
}

#[test]
fn natural_requests_never_dispatch_locally() {
    for input in [
        "open Pages",
        "open browser",
        "wider",
        "open a new doc in pages",
        "replace Draft with Final",
        "打开浏览器",
        "don't open Pages",
    ] {
        assert_eq!(speech_route(input), Ok(Route::Ask));
    }
    assert_eq!(speech_route("Stop!"), Ok(Route::Stop));
}

// Pre-migration regression fixtures only. Never linked into the desktop.
#[cfg(test)]
pub(super) async fn route(
    state: &Runtime,
    text: String,
    expected_turn: u64,
    speech_arrival: Option<Instant>,
) -> Answer<Route> {
    let spoken = speech_arrival.is_some();
    let planner_ready = {
        let s = lock_session(state);
        if !s.current(expected_turn) || spoken != s.handsfree.is_some() {
            return Err("Request superseded. Mute before typing.");
        }
        s.settings.ready()
    };
    let mut goal = match Goal::from_final(&text) {
        Ok(g) => g,
        Err(e) if !spoken && planner_ready && !explicit_unsafe_launch(&text) => {
            let _ = e;
            Goal::Other
        }
        Err(e) => return Err(e),
    };
    let installed = match &goal {
        Goal::OpenApp { app } | Goal::CreateDocument { app } => {
            let cmd = app.clone();
            let resolved = tauri::async_runtime::spawn_blocking(move || {
                launcher::resolve_installed(&cmd, smoke_requested())
            })
            .await
            .map_err(|_| "App lookup interrupted.")?;
            match resolved {
                Ok(canonical) => {
                    match &mut goal {
                        Goal::OpenApp { app } | Goal::CreateDocument { app } => *app = canonical,
                        _ => {}
                    }
                    true
                }
                Err(_) => false,
            }
        }
        _ => false,
    };
    if speech_arrival.is_some_and(|when| when.elapsed() > handsfree::MAX_DELAY) {
        return Err("Speech arrived late. Please repeat the request.");
    }
    let mut s = lock_session(state);
    if !s.current(expected_turn) || spoken != s.handsfree.is_some() {
        return Err("Request superseded.");
    }
    if s.capture.is_some() {
        return Err("Clear the image first.");
    }
    if goal == Goal::LocalControl && s.scope().is_none() && !smoke_requested() {
        let caps = native::capabilities();
        if caps.platform == "macos" && (!caps.accessibility || !caps.global_stop) {
            s.clear_suggestion();
            return Ok(Route::Permission {
                permission: if !caps.accessibility {
                    "accessibility"
                } else {
                    "input"
                },
            });
        }
        if s.candidate.is_some() {
            let (id, app) = s.suggest(text)?;
            return Ok(Route::Target { app, id });
        }
    }
    s.clear_suggestion();
    s.decide(goal, installed, expected_turn)
}

#[cfg(test)]
mod tests {
    use super::*;
    const TASK: &str = "open a new doc in pages";
    #[test]
    fn entire_request_before_name_matching() {
        assert_eq!(
            Goal::from_final("Open a new dock in Pages."),
            Ok(Goal::NeedApp)
        );
        for (s, app) in [
            (TASK, "pages"),
            ("Please create a blank document in Pages.", "Pages"),
            ("make a new TextEdit document", "TextEdit"),
            ("create a new document in Example Editor", "Example Editor"),
            ("ouvre un nouveau doc Pages", "Pages"),
        ] {
            let g = Goal::from_final(s).unwrap();
            assert_eq!(g, Goal::CreateDocument { app: app.into() });
            assert_eq!(g.clone().validated().unwrap(), g);
        }
        assert_eq!(
            Goal::from_final("open Visual Studio Code"),
            Ok(Goal::OpenApp {
                app: "Visual Studio Code".into()
            })
        );
        assert_eq!(
            Goal::from_final("Open my Pages document"),
            Ok(Goal::ExistingDocument)
        );
        assert_eq!(Goal::from_final("Don’t open Pages"), Ok(Goal::Stop));
        assert_eq!(Goal::from_final("Wait"), Ok(Goal::Stop));
        assert_eq!(
            Goal::from_final("How do I open a new doc in Pages?"),
            Ok(Goal::Explain)
        );
        assert_eq!(
            Goal::from_final("create it and email it"),
            Ok(Goal::Compound)
        );
        for bad in [
            "open /tmp",
            "open https://example.invalid",
            "open --shell",
            "open :bundled-reports:",
        ] {
            assert!(Goal::from_final(bad).is_err());
        }
    }

    #[test]
    fn a_tool_name_must_fill_the_entire_app_slot() {
        for (input, name) in [
            ("open File Explorer", "File Explorer"),
            ("Please launch file manager.", "file manager"),
            ("Start Document Viewer", "Document Viewer"),
            ("Ouvre Explorateur de fichiers", "Explorateur de fichiers"),
        ] {
            let goal = Goal::OpenApp { app: name.into() };
            assert_eq!(Goal::from_final(input), Ok(goal.clone()), "{input}");
            assert_eq!(goal.clone().validated(), Ok(goal));
        }
        for input in [
            "open the file in File Explorer",
            "open File Explorer in Downloads",
            "open File Explorer Budget.pdf",
            "open file named Budget",
            "open Budget.PDF",
            "open my recent spreadsheet",
            "ouvre mon fichier dans Pages",
            "ouvre le fichier Budget dans Explorateur de fichiers",
        ] {
            assert_eq!(
                Goal::from_final(input),
                Ok(Goal::ExistingDocument),
                "{input}"
            );
        }
    }

    #[test]
    fn qualifiers_take_precedence_over_a_tool_name() {
        for (input, goal) in [
            ("Don't open File Explorer", Goal::Stop),
            ("N’ouvre pas le fichier", Goal::Stop),
            ("How do I open File Explorer?", Goal::Explain),
            ("Can you show me how to open a file?", Goal::Explain),
            ("Comment ouvrir un fichier ?", Goal::Explain),
            ("Open File Explorer and open Budget.pdf", Goal::Compound),
            ("Ouvre Pages puis ouvre le fichier", Goal::Compound),
        ] {
            assert_eq!(Goal::from_final(input), Ok(goal), "{input}");
        }
    }

    #[test]
    fn questions_and_ui_labels_reach_guide_without_issuing_an_operation() {
        let mut session = Session::new();
        for input in [
            "Why is format not available?",
            "I see no ruler",
            "Point to the Save button",
            "Find the Share menu",
            "Point to the Cancel button",
            "Where is the Stop button?",
            "Why is there no Save button?",
            "Show me the Delete button",
            "What is the difference between Save and Share?",
            "Which button should I use, Save or Delete?",
        ] {
            let goal = Goal::from_final(input).unwrap();
            assert_eq!(goal, Goal::Other, "{input}");
            assert_eq!(session.decide(goal, true, 0), Ok(Route::Ask), "{input}");
            assert!(session.pending_action.is_none());
        }
    }

    #[test]
    fn scoped_labels_stay_whole_and_commands_stay_bounded() {
        for input in [
            "Toggle Show and Hide Sidebar",
            "toggle Expand and Collapse Details",
            "Find the Blue Report",
            "Wait, the green one.",
            "Make it wider",
            "Make it narrower",
        ] {
            assert!(crate::session::assist::legacy_accepts(input), "{input}");
            assert_eq!(Goal::from_final(input), Ok(Goal::LocalControl), "{input}");
        }
        for input in [
            "Toggle A and B",
            "Toggle Show and Hide Sidebar and share it",
            "Toggle Show and Hide Sidebar then undo",
            "Toggle Show and Hide ../file",
            "Toggle Show and Hide",
        ] {
            assert!(!crate::session::assist::legacy_accepts(input), "{input}");
            assert_eq!(Goal::from_final(input), Ok(Goal::Compound), "{input}");
        }
        for input in [
            "Point to Save then delete it",
            "Find the Share menu and send it",
            "open Pages and save",
            "create a new document in Pages or TextEdit",
            "select Blue Report and email it",
            "toggle Delete",
            "wider then undo",
        ] {
            assert_eq!(Goal::from_final(input), Ok(Goal::Compound), "{input}");
        }
        for input in [
            "No, open Pages",
            "Do not open Pages",
            "Don't toggle Show and Hide Sidebar",
            "open Pages not Numbers",
            "Wait",
            "Wait, open Pages",
            "toggle Show and Hide Sidebar, stop",
        ] {
            assert_eq!(Goal::from_final(input), Ok(Goal::Stop), "{input}");
        }
    }

    #[test]
    fn ambiguous_speech_needs_interpretation_and_never_arms_a_launch() {
        let mut s = Session::new();
        s.settings = Arc::new(Settings::default());
        let g = Goal::from_final("Open a new dock in Pages.").unwrap();
        assert!(matches!(
            s.decide(g.clone(), true, 0),
            Ok(Route::Reply { .. })
        ));
        s.settings = Arc::new(Settings {
            model: "test".into(),
            base: "http://localhost:9876/v1".into(),
            ..Settings::default()
        });
        assert_eq!(s.decide(g, true, 0), Ok(Route::Ask));
        assert!(s.pending_action.is_none() && s.in_flight.is_none());
        assert_eq!(s.controller.state(), ControllerState::Idle);
    }

    #[test]
    fn fallback_is_a_proposal_bound_to_the_current_turn() {
        let mut s = Session::new();
        let g = Goal::from_final(TASK).unwrap();
        assert!(matches!(
            s.decide(g.clone(), false, 0),
            Ok(Route::Reply { .. })
        ));
        let Route::Offer { app, id } = s.decide(g.clone(), true, 0).unwrap() else {
            panic!()
        };
        assert_eq!(app, "Pages");
        assert_eq!(s.controller_status().0, "armed");
        assert!(s.decide(g, true, 0).is_err());
        s.stop_all();
        assert!(!s.current(id));
        assert!(s.pending_action.is_none());
    }
    #[test]
    fn provider_shapes_cannot_route_compound_or_malformed_app_names() {
        for app in ["One and send", "https://example.invalid", "../bin"] {
            assert!(Goal::OpenApp { app: app.into() }.validated().is_err());
        }
        assert!(Goal::Stop.validated().is_err());
    }

    #[test]
    fn browser_roles_polite_suffixes_and_llm_first_routing() {
        assert_eq!(
            Goal::from_final("open browser"),
            Ok(Goal::OpenApp {
                app: "browser".into()
            })
        );
        assert_eq!(
            Goal::from_final("open my browser"),
            Ok(Goal::OpenApp {
                app: "my browser".into()
            })
        );
        assert_eq!(
            Goal::from_final("Open Chrome, please."),
            Ok(Goal::OpenApp {
                app: "Chrome".into()
            })
        );

        let mut s = Session::new();
        s.settings = Arc::new(Settings {
            model: "test-model".into(),
            base: "http://localhost:9876/v1".into(),
            ..Settings::default()
        });
        for natural in [
            Goal::OpenApp {
                app: "music player".into(),
            },
            Goal::Explain,
            Goal::ExistingDocument,
            Goal::Compound,
            Goal::NeedApp,
            Goal::Other,
        ] {
            assert_eq!(s.decide(natural, false, 0), Ok(Route::Ask));
        }
        assert_eq!(s.decide(Goal::Stop, false, 0), Ok(Route::Stop));
        assert!(explicit_unsafe_launch("open /tmp"));
        assert!(explicit_unsafe_launch("open https://example.org"));
        assert!(explicit_unsafe_launch("open --shell"));
        assert!(!explicit_unsafe_launch(
            "Start by summarizing our Q3 roadmap, please!"
        ));
    }
}
