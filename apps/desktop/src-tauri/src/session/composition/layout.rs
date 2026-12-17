//! Native object IDs and fixed canvas layout. The semantic proposal supplies
//! content, never coordinates on create, arbitrary styles, or external media.
use super::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const WIDTH: i32 = 1280;
const HEIGHT: i32 = 720;
const FIT: &str = "The text does not fit its frame. Shorten it or reduce the point size.";
const INVALID: &str = "Use visible plain text without hidden controls.";
const CHART: &str = "Use 1–12 unique chart labels and one exact integer value per label.";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PageInput {
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) caption: String,
    pub(crate) chart: Option<Chart>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Chart {
    pub(crate) labels: Vec<String>,
    pub(crate) values: Vec<i64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Page {
    pub id: u64,
    pub objects: Vec<Object>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Object {
    pub id: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    #[serde(flatten)]
    content: Content,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Content {
    Title(Text),
    Body(Text),
    Caption(Text),
    Chart(Chart),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Text {
    text: String,
    points: i32,
}

impl Content {
    fn text(&self) -> Option<&Text> {
        match self {
            Self::Title(t) | Self::Body(t) | Self::Caption(t) => Some(t),
            Self::Chart(_) => None,
        }
    }
    fn text_mut(&mut self) -> Option<&mut Text> {
        match self {
            Self::Title(t) | Self::Body(t) | Self::Caption(t) => Some(t),
            Self::Chart(_) => None,
        }
    }
}

pub(super) fn validate_text(text: &str, limit: usize) -> Result<()> {
    if text.trim().is_empty() || text.chars().count() > limit || text.chars().any(|c| {
        (c.is_control() && c != '\n') ||
        matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}')
    }) {
        return Err(INVALID);
    }
    Ok(())
}

impl Chart {
    fn validate(&self) -> Result<()> {
        let mut seen = HashSet::new();
        if !(1..=12).contains(&self.labels.len())
            || self.labels.len() != self.values.len()
            || self
                .values
                .iter()
                .any(|n| n.unsigned_abs() > 9_007_199_254_740_991)
        {
            return Err(CHART);
        }
        for label in &self.labels {
            validate_text(label, 48)?;
            if label.contains('\n') || !seen.insert(label.trim().to_lowercase()) {
                return Err(CHART);
            }
        }
        Ok(())
    }
}

// A fit estimate in hundredths of an em, not a claim about rendered ink.
// Keep explicit line breaks, wrap whole words, and reserve line spacing.
fn fits(value: &Text, width: i32, height: i32) -> bool {
    if !(8..=96).contains(&value.points) {
        return false;
    }
    let available = width * 75 / value.points; // 96 px/in, 72 pt/in
    let mut lines = 0;
    for line in value.text.split('\n') {
        let mut used = 0;
        lines += 1;
        for word in line.split_inclusive(char::is_whitespace) {
            let size: i32 = word
                .chars()
                .map(|ch| match ch {
                    ch if ch.is_whitespace() => 28,
                    'i' | 'l' | 'j' | '!' | '.' | ',' | ':' | ';' => 28,
                    'M' | 'W' | 'm' | 'w' => 85,
                    'A'..='Z' => 66,
                    ch if ch.is_ascii() => 53,
                    _ => 100,
                })
                .sum();
            if size > available {
                return false;
            }
            if used + size > available {
                lines += 1;
                used = 0;
            }
            used += size;
        }
    }
    // 1.15 line spacing, rounded by comparing rational values.
    lines * value.points * 115 <= height * 75
}

fn adjust(current: i32, value: i32, relative: bool) -> Result<i32> {
    if relative {
        current
            .checked_add(value)
            .ok_or("The requested change is outside the canvas limits.")
    } else {
        Ok(value)
    }
}

impl Object {
    pub fn replace(&mut self, text: String) -> Result<()> {
        self.content
            .text_mut()
            .ok_or("Choose a text object to revise.")?
            .text = text;
        Ok(())
    }
    pub fn resize(&mut self, points: i32, relative: bool) -> Result<()> {
        let item = self
            .content
            .text_mut()
            .ok_or("Choose a text object to resize.")?;
        item.points = adjust(item.points, points, relative)?;
        Ok(())
    }
    pub fn move_chart(&mut self, x: i32, y: i32, relative: bool) -> Result<()> {
        if !matches!(self.content, Content::Chart(_)) {
            return Err("Choose an editable chart to reposition.");
        }
        self.x = adjust(self.x, x, relative)?;
        self.y = adjust(self.y, y, relative)?;
        Ok(())
    }
    fn validate(&self) -> Result<()> {
        if self.x < 0
            || self.y < 0
            || self.width <= 0
            || self.height <= 0
            || self.x > WIDTH - self.width
            || self.y > HEIGHT - self.height
        {
            return Err("Keep the entire object on the canvas.");
        }
        if let Content::Chart(chart) = &self.content {
            return chart.validate();
        }
        if let Some(t) = self.content.text() {
            validate_text(&t.text, 2000)?;
            if !fits(t, self.width, self.height) {
                return Err(FIT);
            }
        }
        Ok(())
    }
    fn overlaps(&self, other: &Self) -> bool {
        self.x < other.x + other.width
            && other.x < self.x + self.width
            && self.y < other.y + other.height
            && other.y < self.y + self.height
    }
}

impl Page {
    pub fn create(input: PageInput, next: &mut u64) -> Result<Self> {
        let mut allocate = || -> Result<u64> {
            *next = next.checked_add(1).ok_or("Object IDs exhausted.")?;
            Ok(*next)
        };
        let id = allocate()?;
        let mut objects = Vec::new();
        let mut push = |content, x, y, width, height| -> Result<()> {
            objects.push(Object {
                id: allocate()?,
                content,
                x,
                y,
                width,
                height,
            });
            Ok(())
        };
        let text = |text, points| Text { text, points };
        if let Some(chart) = input.chart {
            push(Content::Title(text(input.title, 42)), 76, 100, 1128, 100)?;
            push(Content::Body(text(input.body, 22)), 76, 240, 396, 240)?;
            push(Content::Chart(chart), 536, 232, 580, 320)?;
        } else {
            push(Content::Title(text(input.title, 60)), 76, 170, 1128, 160)?;
            push(Content::Body(text(input.body, 26)), 76, 370, 1050, 160)?;
        }
        if !input.caption.is_empty() {
            push(Content::Caption(text(input.caption, 14)), 76, 606, 1128, 56)?;
        }
        let page = Self { id, objects };
        page.validate()?;
        Ok(page)
    }
    pub fn same_objects(&self, other: &Page) -> bool {
        self.id == other.id
            && self.objects.len() == other.objects.len()
            && self.objects.iter().zip(&other.objects).all(|(a, b)| {
                a.id == b.id
                    && std::mem::discriminant(&a.content) == std::mem::discriminant(&b.content)
            })
    }
    pub fn validate(&self) -> Result<()> {
        for (i, object) in self.objects.iter().enumerate() {
            object.validate()?;
            if self.objects[..i].iter().any(|prior| object.overlaps(prior)) {
                return Err("The proposed position overlaps another object.");
            }
        }
        Ok(())
    }
    pub fn reuse(&mut self, source: &Page) -> Result<()> {
        for object in &mut self.objects {
            let role = std::mem::discriminant(&object.content);
            let template = source
                .objects
                .iter()
                .find(|other| std::mem::discriminant(&other.content) == role)
                .and_then(|other| other.content.text());
            if let (Some(from), Some(to)) = (template, object.content.text_mut()) {
                to.points = from.points;
            }
        }
        self.validate()
    }
}
