//! Personal rules: Sheet Metal and Plastic Rules kept in the user's profile and offered by their
//! manager in every design (#9346, #26238). Picking one only fills the open manager; the manager's
//! OK adds it to the design, or updates the design's rule of that name, as for any rule. The
//! design keeps its own copy, so it builds the same where the profile has no such rule.
//!
//! Both managers show the same words (`sheet.personal_rules.*`), as only one is open at a time.

use serde::{Deserialize, Serialize, de};
use solidcraft_engine::doc::{DocError, Document, expr};
use std::collections::BTreeMap;

use crate::dialogs::{Dialog, Kind};
use crate::tool_form::presets::{NamePrompt, PersonalState};
use crate::ui_kit::{self, Text};
use solidcraft_ui_text::tr_by_id;

pub(crate) const MAX_RULES: usize = 64;
/// The longest rule name `sheet.manage_rules` and `plastic.manage_rules` take.
pub(crate) const MAX_NAME: usize = 128;
pub(crate) const MAX_EXPRESSION: usize = 512;

pub(crate) const INVALID_NAME: &str = "sheet.personal_rules.invalid_name";
pub(crate) const NUMBER_WITHOUT_UNIT: &str = "sheet.personal_rules.number_without_unit";

/// What one manager's rules add to the shared library, section and name prompt.
pub trait PersonalRule: Clone + Serialize + de::DeserializeOwned {
    /// The dialog state the rule manager keeps.
    type Manager;
    /// The section's id in the manager's panel.
    const SECTION: &str;

    /// The rule manager `kind` is, if it is this one.
    fn manager(kind: &Kind) -> Option<&Self::Manager>;
    fn manager_mut(kind: &mut Kind) -> Option<&mut Self::Manager>;
    /// The name of the rule the manager shows: the design's rule picked, or the new rule's name.
    fn shown_name(manager: &Self::Manager, doc: &Document) -> String;

    fn name(&self) -> &str;
    fn set_name(&mut self, name: String);
    /// Values a newer version saved.
    fn unknown(&self) -> &BTreeMap<String, serde_json::Value>;
    /// The shape of a stored row.
    fn validate(&self) -> Result<(), &'static str>;
    fn same_values(&self, other: &Self) -> bool;
    /// The rule the manager shows, under `name`, as the manager's OK would take it.
    fn capture(manager: &Self::Manager, name: &str, doc: &Document) -> Result<Self, &'static str>;
    /// Fill the manager with this rule. Nothing changes in the design until the manager's OK.
    fn recall(&self, manager: &mut Self::Manager, doc: &Document) -> Result<(), &'static str>;
}

pub(crate) fn valid_text(text: &str, max: usize) -> bool {
    text.len() <= max && !text.chars().any(char::is_control)
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name == name.trim() && valid_text(name, MAX_NAME)
}

/// Whether a newer version's values are few and short enough to keep.
pub(crate) fn valid_unknown(unknown: &BTreeMap<String, serde_json::Value>) -> bool {
    unknown.len() <= 8
        && unknown.iter().all(|(key, value)| {
            !key.is_empty()
                && valid_text(key, 64)
                && match value {
                    serde_json::Value::String(text) => valid_text(text, MAX_EXPRESSION),
                    serde_json::Value::Bool(_) | serde_json::Value::Number(_) | serde_json::Value::Null => true,
                    _ => false,
                }
        })
}

/// A length as the rule keeps it, its numbers without a unit read in `unit`, as the manager's OK
/// would: a bare number takes the unit, an expression without a unit is read in it, and a number
/// added to a length gets it (`Thickness + 0.02 in`). Anything else is kept as written. `invalid` is
/// the manager's message for a value it can't use.
pub(crate) fn portable_length(
    text: &str,
    unit: &str,
    lookup: &dyn Fn(&str) -> Result<expr::Value, DocError>,
    invalid: &'static str,
) -> Result<String, &'static str> {
    let text = text.trim();
    // A definition (`T = 2`) would name a parameter of this design only.
    if text.is_empty() || !valid_text(text, MAX_EXPRESSION) || expr::definition(text).is_some() {
        return Err(invalid);
    }
    if expr::is_bare_number(text) {
        return Ok(format!("{text} {unit}"));
    }
    let value = expr::eval_with(text, lookup).map_err(|_| invalid)?;
    let units_given = expr::eval_with_units_given(text, lookup).is_some();
    if value.unitless() {
        // (`(Thickness + 0.02) / Thickness`: the unit after it says nothing of the 0.02)
        return if units_given { Ok(format!("({text}) * 1 {unit}")) } else { Err(NUMBER_WITHOUT_UNIT) };
    }
    if !units_given {
        let scale = expr::unit_info(unit).map_or(1.0, |(_, scale)| scale);
        return expr::with_unit_on_added_numbers(text, unit, scale, lookup).ok_or(NUMBER_WITHOUT_UNIT);
    }
    Ok(text.into())
}

/// Stored as one preference array. A malformed row cannot discard unrelated preferences or valid
/// rows. The rows and every user-controlled string are bounded.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Library<R>(pub(crate) Vec<R>);

impl<R> Default for Library<R> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<'de, R: PersonalRule> Deserialize<'de> for Library<R> {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct LibraryVisitor<R>(std::marker::PhantomData<R>);
        impl<'de, R: PersonalRule> de::Visitor<'de> for LibraryVisitor<R> {
            type Value = Library<R>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an array of personal rules")
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Library<R>, A::Error> {
                let mut library = Library::default();
                for _ in 0..MAX_RULES {
                    let Some(row) = seq.next_element::<serde_json::Value>()? else { return Ok(library) };
                    if let Ok(rule) = serde_json::from_value::<R>(row)
                        && rule.validate().is_ok()
                        && library.find(rule.name()).is_none()
                    {
                        library.0.push(rule);
                    }
                }
                while seq.next_element::<de::IgnoredAny>()?.is_some() {}
                Ok(library)
            }
        }
        deserializer.deserialize_seq(LibraryVisitor(std::marker::PhantomData))
    }
}

impl<R: PersonalRule> Library<R> {
    /// Names are unique ignoring case.
    pub(crate) fn find(&self, name: &str) -> Option<usize> {
        if name.is_empty() {
            return None;
        }
        self.0.iter().position(|item| item.name() == name).or_else(|| {
            let folded = name.to_lowercase();
            self.0.iter().position(|item| item.name().to_lowercase() == folded)
        })
    }

    fn save(&mut self, manager: &R::Manager, name: &str, doc: &Document) -> Result<(), &'static str> {
        if self.find(name.trim()).is_some() {
            return Err("sheet.personal_rules.name_exists");
        }
        if self.0.len() >= MAX_RULES {
            return Err("sheet.personal_rules.full");
        }
        self.0.push(R::capture(manager, name, doc)?);
        Ok(())
    }

    fn modified(&self, selected: &str, manager: &R::Manager, doc: &Document) -> bool {
        self.find(selected).and_then(|index| self.0.get(index)).is_some_and(|saved| match R::capture(manager, saved.name(), doc) {
            Ok(current) => !current.same_values(saved),
            Err(_) => true,
        })
    }

    pub(crate) fn overwrite(&mut self, selected: &str, manager: &R::Manager, doc: &Document) -> Result<(), &'static str> {
        let index = self.find(selected).ok_or("sheet.personal_rules.missing")?;
        let saved = self.0.get(index).ok_or("sheet.personal_rules.missing")?;
        if !saved.unknown().is_empty() {
            return Err("sheet.personal_rules.unsupported");
        }
        let candidate = R::capture(manager, saved.name(), doc)?;
        // Capture and its checks finish before the saved rule is replaced.
        *self.0.get_mut(index).ok_or("sheet.personal_rules.missing")? = candidate;
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn rename(&mut self, old: &str, new: &str) -> Result<(), &'static str> {
        let new = new.trim();
        if !valid_name(new) {
            return Err(INVALID_NAME);
        }
        let index = self.find(old).ok_or("sheet.personal_rules.missing")?;
        if self.find(new).is_some_and(|other| other != index) {
            return Err("sheet.personal_rules.name_exists");
        }
        let rule = self.0.get_mut(index).ok_or("sheet.personal_rules.missing")?;
        rule.set_name(new.into());
        Ok(())
    }
}

/// One section above a rule manager's fields. Only the library is kept in the
/// preferences; the selection, errors and the naming prompt belong to this dialog.
pub(crate) fn rows<R: PersonalRule>(host: &mut impl crate::dialogs::tool_body::ToolBody, d: &mut Dialog, library: &mut Library<R>, doc: &Document) {
    let Some(manager) = R::manager_mut(&mut d.kind) else { return };
    if !host.expanded(R::SECTION, "sheet.personal_rules.title", false) {
        return;
    }
    let state = d.personal_presets.get_or_insert_with(Default::default);
    let intent = crate::tool_form::presets::personal(
        host,
        crate::tool_form::presets::Personal {
            prefix: "sheet.personal_rules",
            label: "rule",
            count: library.0.len(),
            name: &|index| library.0.get(index).map(R::name),
            active: library.find(&state.selected),
            selected: &state.selected,
            modified: library.modified(&state.selected, manager, doc),
            confirming: state.confirming_delete,
            error: state.error.filter(|_| state.prompt.is_none()),
        },
    );
    if let Some(selected) = intent.select
        && selected != state.selected
    {
        state.selected = selected;
        state.error = library.find(&state.selected).and_then(|index| library.0.get(index)).and_then(|item| item.recall(manager, doc).err());
        state.prompt = None;
        state.confirming_delete = false;
    }
    if intent.overwrite {
        state.error = library.overwrite(&state.selected, manager, doc).err();
        state.confirming_delete = false;
    }
    if intent.save || intent.rename {
        state.prompt =
            Some(NamePrompt { name: if intent.rename { state.selected.clone() } else { R::shown_name(manager, doc) }, renaming: intent.rename });
        state.error = None;
        state.confirming_delete = false;
    }
    if intent.delete {
        state.confirming_delete = true;
        state.error = None;
    }
    if intent.confirm {
        if let Some(index) = library.find(&state.selected) {
            library.0.remove(index);
        }
        **state = PersonalState::default();
    } else if intent.cancel {
        state.confirming_delete = false;
    }
}

/// Global shortcuts run before dialogs. A pending name prompt owns their keyboard even when
/// Escape has already left its text field. Stale state cannot block other tools.
pub(crate) fn name_prompt_open<R: PersonalRule>(dialog: Option<&Dialog>) -> bool {
    dialog.is_some_and(|d| R::manager(&d.kind).is_some() && d.personal_presets.as_ref().is_some_and(|state| state.prompt.is_some()))
}

/// Drawn after the manager's card, so the prompt owns input and its footer handles. `true` also
/// covers the prompt's frame: its Enter and Cancel never reach the manager.
pub(crate) fn name_prompt<R: PersonalRule>(ctx: &egui::Context, d: &mut Dialog, library: &mut Library<R>, doc: &Document) -> bool {
    let Some(manager) = R::manager_mut(&mut d.kind) else { return false };
    let Some(mut prompt) = d.personal_presets.as_mut().and_then(|state| state.prompt.take()) else { return false };
    let state = d.personal_presets.get_or_insert_with(Default::default);
    let title = tr_by_id(if prompt.renaming { "sheet.personal_rules.rename" } else { "sheet.personal_rules.save" });
    let (closed, action) = ui_kit::Confirm::new(egui::Id::unique("personal_sheet_rule_name"), "save", title)
        .actions(if prompt.renaming { tr!("sheet.personal_rules.rename") } else { solidcraft_ui_text::tr_label("Save") }, "Cancel", None)
        .show(ctx, true, |ui| {
            ui_kit::row(ui, "sheet.personal_rules.name", |ui| {
                ui_kit::focused_text_field(ui, &mut prompt.name, tr!("sheet.personal_rules.name_hint"))
            });
            // Keep an over-long name for a clear error, but bound what the prompt holds.
            if prompt.name.len() > MAX_EXPRESSION {
                let end = prompt.name.char_indices().map(|(index, _)| index).take_while(|index| *index <= MAX_EXPRESSION).last().unwrap_or(0);
                prompt.name.truncate(end);
            }
            if let Some(error) = state.error {
                ui_kit::text(ui, tr_by_id(error), Text::Report("personal_sheet_rules_name_error", true));
            }
        });
    ctx.input_mut(|input| {
        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
    });
    if closed || action == ui_kit::Action::Cancel {
        state.error = None;
    } else if action == ui_kit::Action::Ok {
        state.error =
            if prompt.renaming { library.rename(&state.selected, &prompt.name).err() } else { library.save(manager, &prompt.name, doc).err() };
        if state.error.is_none() {
            state.selected = prompt.name.trim().into();
        } else {
            state.prompt = Some(prompt);
        }
    } else {
        state.prompt = Some(prompt);
    }

    true
}
