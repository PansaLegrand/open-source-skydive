//! Whole-request routing. No model or window text can grant a permit.
//! The same Goal is used by typed input, finalized speech and validated proposals.
use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Goal {
    OpenApp { app: String },
    CreateDocument { app: String },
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
    launcher::parse(&format!("open {input}")).map_err(|_| UNSAFE)
}

fn normal(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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
    pub(crate) fn from_final(input: &str) -> Answer<Self> {
        use Goal::*;
        if input.trim().is_empty() || input.len() > 4096 || input.chars().any(char::is_control) {
            return Err(UNSAFE);
        }
        let phrase = normal(input.trim().trim_end_matches(['.', '!', '?']));
        let lower = phrase.to_ascii_lowercase();
        let words = lower.split_whitespace().collect::<Vec<_>>();
        if matches!(
            lower.as_str(),
            "stop" | "cancel" | "pause" | "wait" | "hold on"
        ) {
            return Ok(Stop);
        }
        if words.iter().any(|w| {
            matches!(
                w.trim_matches([',', '.']),
                "don't"
                    | "don’t"
                    | "never"
                    | "not"
                    | "cancel"
                    | "stop"
                    | "pause"
                    | "instead"
                    | "except"
                    | "no"
                    | "ne"
                    | "pas"
            )
        }) {
            return Ok(Stop);
        }
        let instruction = lower.strip_prefix("please ").unwrap_or(&lower);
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
        let document = words.iter().any(|w| {
            matches!(
                *w,
                "doc" | "document" | "file" | "spreadsheet" | "presentation"
            )
        });
        if how {
            return Ok(if document { Explain } else { Other });
        }
        if words.iter().any(|w| {
            matches!(
                w.trim_matches([',', '.', ';']),
                "and"
                    | "then"
                    | "also"
                    | "but"
                    | "or"
                    | "et"
                    | "send"
                    | "email"
                    | "publish"
                    | "share"
                    | "upload"
                    | "delete"
                    | "overwrite"
                    | "save"
            )
        }) {
            return Ok(Compound);
        }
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
        let creating = matches!(
            instruction.split_whitespace().next(),
            Some(
                "new"
                    | "open"
                    | "make"
                    | "create"
                    | "start"
                    | "launch"
                    | "ouvre"
                    | "crée"
                    | "creer"
                    | "créer"
            )
        );
        let new = words
            .iter()
            .any(|w| matches!(*w, "new" | "blank" | "nouveau" | "vierge"))
            || instruction.starts_with("create ")
            || instruction.starts_with("make ");
        if creating && document && new {
            // Bound the application slot to a whole phrase. Unknown templates,
            // destinations and existing documents must never be discarded.
            let noun = words
                .iter()
                .position(|w| {
                    matches!(
                        *w,
                        "document" | "doc" | "file" | "spreadsheet" | "presentation"
                    )
                })
                .unwrap();
            let start = words.len() - instruction.split_whitespace().count();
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
            && ((document && !instruction.starts_with("open file explorer"))
                || words.iter().any(|w| {
                    matches!(
                        *w,
                        "my" | "existing" | "recent" | "previous" | "that" | "this" | "it"
                    )
                }))
        {
            return Ok(ExistingDocument);
        }
        if ["open ", "start ", "launch "]
            .iter()
            .any(|p| instruction.starts_with(p))
        {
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
        if super::assist::accepts(input) {
            return Ok(LocalControl);
        }
        Ok(Other)
    }

    pub(crate) fn validated(self) -> Answer<Self> {
        match self {
            Self::CreateDocument { app } => Ok(Self::CreateDocument {
                app: app_name(app.trim())?,
            }),
            Self::OpenApp { app } => match Self::from_final(&format!("open {}", app.trim()))? {
                goal @ Self::OpenApp { .. } => Ok(goal),
                _ => Err(UNSAFE),
            },
            _ => Err("Unsupported model goal."),
        }
    }
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Route {
    Launch { app: String },
    Offer { app: String, id: u64 },
    Reply { message: String },
    Control,
    Stop,
    Ask,
}

fn reply(message: impl Into<String>) -> Route {
    Route::Reply {
        message: message.into(),
    }
}

impl Session {
    fn decide(&mut self, goal: Goal, installed: bool, expected_turn: u64) -> Answer<Route> {
        if !self.current(expected_turn) {
            return Err("Request superseded.");
        }
        match goal {
            Goal::Stop=>Ok(Route::Stop),
            Goal::Compound=>Ok(reply("I can’t complete all those steps safely. Ask for one step at a time. Nothing was sent or changed.")),
            Goal::NeedApp=>Ok(reply("Which app and template did you mean? I can open an installed app, but can’t create the document yet.")),
            Goal::ExistingDocument=>Ok(reply("Which existing document do you mean? Open it in its app first. I haven’t created or changed anything.")),
            Goal::Explain if !self.settings.ready()=>Ok(reply("To create a document, open your editor, choose File → New, then choose a blank template if asked. I haven’t opened anything.")),
            Goal::Explain | Goal::Other=>Ok(Route::Ask),
            Goal::LocalControl=>Ok(Route::Control),
            Goal::OpenApp { app } | Goal::CreateDocument { app } if !installed =>
                Ok(reply(format!("I couldn’t find one installed app called {}. Check the app name. Nothing was opened.",display_name(&app)))),
            Goal::OpenApp{app}=>Ok(Route::Launch{app}),
            Goal::CreateDocument{app}=>{
                let id=self.begin_turn()?;
                self.arm_launch(id,app.clone())?;
                Ok(Route::Offer{app:display_name(&app),id})
            }
        }
    }
}

#[tauri::command]
pub async fn route_request(
    window: WebviewWindow,
    state: State<'_, Runtime>,
    text: String,
    expected_turn: u64,
) -> Answer<Route> {
    check_main(&window)?;
    let goal = Goal::from_final(&text)?;
    let installed = if let Goal::OpenApp { app } | Goal::CreateDocument { app } = &goal {
        let cmd = format!("open {app}");
        tauri::async_runtime::spawn_blocking(move || {
            launcher::matches_installed(&cmd, smoke_requested())
        })
        .await
        .map_err(|_| "App lookup interrupted.")?
    } else {
        false
    };
    let mut s = lock_session(&state);
    if s.capture.is_some() {
        return Err("Clear the image first.");
    }
    s.decide(goal, installed, expected_turn)
}

#[cfg(test)]
mod tests {
    use super::*;
    const TASK: &str = "open a new doc in pages";
    #[test]
    fn entire_request_before_name_matching() {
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
        for app in [
            "a new doc in pages",
            "One and send",
            "https://example.invalid",
            "../bin",
        ] {
            assert!(Goal::OpenApp { app: app.into() }.validated().is_err());
        }
        assert!(Goal::Stop.validated().is_err());
    }
}
