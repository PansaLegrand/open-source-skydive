//! A validated change is computed on a private copy. The planner can
//! reference published objects but cannot name queued pages or mint IDs.
use super::layout::{Object, Page, PageInput};
use super::Result;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const PAGE: &str = "Choose a materialized page from the current draft.";
const OBJECT: &str = "The object is missing or belongs to a different page.";
const SELECT: &str = "Select the intended page before editing it.";

// The host owns these named palettes. Neither the provider nor the draft
// supplies color expressions, themes, templates or external resources.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Palette {
    #[default]
    Harbor,
    Ink,
    Clay,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Proposal {
    Create {
        pages: Vec<PageInput>,
    },
    Select {
        page: u64,
    },
    ReplaceText {
        page: u64,
        object: u64,
        text: String,
    },
    Size {
        page: u64,
        object: u64,
        points: i32,
        relative: bool,
    },
    MoveChart {
        page: u64,
        object: u64,
        x: i32,
        y: i32,
        relative: bool,
    },
    ReuseStyle {
        page: u64,
    },
    Restyle {
        palette: Palette,
    },
    Undo {},
    Resume {},
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    pub goal: String,
    pub palette: Palette,
    pub selected: Option<u64>,
    pub pages: Vec<Page>,
    pub pending: VecDeque<Page>,
}

impl Draft {
    pub fn same_identity(&self, other: &Draft) -> bool {
        self.selected == other.selected
            && self.pages.len() == other.pages.len()
            && self.pending.len() == other.pending.len()
            && self
                .pages
                .iter()
                .chain(&self.pending)
                .zip(other.pages.iter().chain(&other.pending))
                .all(|(page, expected)| page.same_objects(expected))
    }

    fn selected_index(&self, id: u64) -> Result<usize> {
        if self.selected != Some(id) {
            return Err(SELECT);
        }
        self.pages.iter().position(|page| page.id == id).ok_or(PAGE)
    }

    fn edit(
        &mut self,
        page: u64,
        object: u64,
        update: impl FnOnce(&mut Object) -> Result<()>,
    ) -> Result<u64> {
        let index = self.selected_index(page)?;
        let current = &mut self.pages[index];
        let target = current
            .objects
            .iter_mut()
            .find(|item| item.id == object)
            .ok_or(OBJECT)?;
        update(target)?;
        current.validate()?;
        Ok(object)
    }

    // Only this operation can publish a previously planned page.
    pub fn append(&mut self) -> Result<u64> {
        let page = self
            .pending
            .pop_front()
            .ok_or("There are no remaining pages to resume.")?;
        let id = page.id;
        page.validate()?;
        self.pages.push(page);
        self.selected = Some(id);
        Ok(id)
    }

    pub fn prepare(&mut self, proposal: Proposal, request: &str, next: &mut u64) -> Result<u64> {
        match proposal {
            Proposal::Create { pages } => {
                if !self.pages.is_empty() || !self.pending.is_empty() {
                    return Err("A draft already exists. Creating another would replace it.");
                }
                if !(1..=32).contains(&pages.len()) {
                    return Err("Provide between 1 and 32 pages.");
                }
                self.goal = request.to_owned();
                self.pending = pages
                    .into_iter()
                    .map(|input| Page::create(input, next))
                    .collect::<Result<_>>()?;
                self.append()
            }
            Proposal::Select { page } => {
                if !self.pages.iter().any(|p| p.id == page) {
                    return Err(PAGE);
                }
                self.selected = Some(page);
                Ok(page)
            }
            Proposal::ReplaceText { page, object, text } => {
                self.edit(page, object, |item| item.replace(text))
            }
            Proposal::Size {
                page,
                object,
                points,
                relative,
            } => self.edit(page, object, |item| item.resize(points, relative)),
            Proposal::MoveChart {
                page,
                object,
                x,
                y,
                relative,
            } => self.edit(page, object, |item| item.move_chart(x, y, relative)),
            Proposal::ReuseStyle { page } => {
                let index = self.selected_index(page)?;
                let (before, later) = self.pages.split_at_mut(index + 1);
                let template = &before[index];
                if later.is_empty() && self.pending.is_empty() {
                    return Err("There are no later pages to restyle.");
                }
                for other in later.iter_mut().chain(self.pending.iter_mut()) {
                    other.reuse(template)?;
                }
                Ok(page)
            }
            Proposal::Restyle { palette } => {
                let page = self.selected.ok_or(PAGE)?;
                self.selected_index(page)?;
                if self.palette == palette {
                    return Err("The draft already uses this palette.");
                }
                self.palette = palette;
                Ok(page)
            }
            Proposal::Resume {} => self.append(),
            Proposal::Undo {} => Err("An undo requires a verified native inverse."),
        }
    }
}
