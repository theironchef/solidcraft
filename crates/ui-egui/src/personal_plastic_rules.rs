//! Personal Plastic Rules (#26238): plastic rules kept in the user's profile and offered by the
//! Plastic Rules manager of every design ([`crate::personal_rules`]).

use serde::{Deserialize, Serialize};
use solidcraft_engine::doc::plastic::PlasticRule;
use solidcraft_engine::doc::{DocError, Document, expr};
use std::collections::BTreeMap;

use crate::dialogs::{Dialog, Kind};
use crate::dialogs_plastic::{Pl, authored_values, rule_keys};
use crate::personal_rules::{self, INVALID_NAME, MAX_EXPRESSION, MAX_NAME, PersonalRule, portable_length, valid_name, valid_text};

const INVALID_VALUES: &str = "plastic.personal_rules.invalid_values";

/// A personal rule. Every length carries its unit, so the rule gives the same walls in a
/// millimetre or an inch design; `Thickness` and other expressions are kept as written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    #[serde(flatten)]
    rule: PlasticRule,
    /// Values a newer version saved. They survive renaming and are never dropped silently: a rule
    /// that has them can't be recalled or overwritten here.
    #[serde(flatten)]
    unknown: BTreeMap<String, serde_json::Value>,
}

/// The personal rules of the profile.
pub type Library = personal_rules::Library<Rule>;

impl PersonalRule for Rule {
    type Manager = Pl;
    const SECTION: &str = "personal_plastic_rules";

    fn manager(kind: &Kind) -> Option<&Pl> {
        if let Kind::Plastic(pl @ Pl::Rules { .. }) = kind { Some(pl) } else { None }
    }

    fn manager_mut(kind: &mut Kind) -> Option<&mut Pl> {
        if let Kind::Plastic(pl @ Pl::Rules { .. }) = kind { Some(pl) } else { None }
    }

    fn shown_name(pl: &Pl, doc: &Document) -> String {
        let Pl::Rules { pick, name, .. } = pl else { return String::new() };
        doc.plastic_rules().get(*pick).map_or_else(|| name.trim().to_string(), |rule| rule.name.clone())
    }

    fn name(&self) -> &str {
        &self.rule.name
    }

    fn set_name(&mut self, name: String) {
        self.rule.name = name;
    }

    fn unknown(&self) -> &BTreeMap<String, serde_json::Value> {
        &self.unknown
    }

    /// Values are evaluated only in a design (capture and the manager's OK), never when the
    /// preferences load.
    fn validate(&self) -> Result<(), &'static str> {
        if !valid_name(&self.rule.name) {
            return Err(INVALID_NAME);
        }
        if self.rule.material.chars().count() > MAX_NAME
            || self.rule.material.chars().any(char::is_control)
            // Its lengths carry their unit, so it has none of its own.
            || !self.rule.units.is_empty()
            || self.rule.fields().into_iter().any(|(_, text, _)| text.trim().is_empty() || !valid_text(text, MAX_EXPRESSION))
            || !personal_rules::valid_unknown(&self.unknown)
        {
            return Err(INVALID_VALUES);
        }
        Ok(())
    }

    fn same_values(&self, other: &Self) -> bool {
        self.rule.material == other.rule.material && self.rule.fields() == other.rule.fields()
    }

    /// The design must accept the rule as the manager's OK would.
    fn capture(pl: &Pl, name: &str, doc: &Document) -> Result<Self, &'static str> {
        let Pl::Rules { pick, values, .. } = pl else { return Err(INVALID_VALUES) };
        let rules = doc.plastic_rules();
        let shown = rules.get(*pick).or(rules.first());
        let authored = authored_values(doc, shown, values);
        let mut rule = PlasticRule::library().into_iter().next().ok_or(INVALID_VALUES)?;
        rule.name = name.trim().into();
        rule.material = authored.first().map(|material| material.trim().to_string()).unwrap_or_default();
        rule.units = String::new();
        let (vals, _) = doc.param_values();
        // `Thickness` is the rule's own; its fields come thickness first.
        let mut thickness = None;
        for (index, key) in rule_keys().into_iter().enumerate() {
            let text = authored.get(index + 1).map_or("", |text| text.trim());
            let lookup = |n: &str| match thickness {
                Some(t) if n == "Thickness" => Ok(expr::Value::length(t)),
                _ => vals.get(n).copied().ok_or_else(|| DocError::Expr(format!("unknown parameter `{n}`"))),
            };
            let kept = shown.and_then(|rule| rule.fields().into_iter().find(|(k, ..)| *k == key));
            let kind = kept.as_ref().map_or(expr::Kind::Length, |(.., kind)| *kind);
            let text = if kind == expr::Kind::Length {
                // What a person types is in the design's unit. An expression the rule shown has
                // already is in the rule's own, which stays when the design's unit changes.
                let own = shown.filter(|_| !expr::is_bare_number(text) && kept.is_some_and(|(_, e, _)| e.trim() == text));
                portable_length(text, expr::length_unit_or_mm(own.map_or(&doc.units, |rule| &rule.units)), &lookup, INVALID_VALUES)?
            } else if expr::definition(text).is_some() {
                return Err(INVALID_VALUES);
            } else {
                text.to_string()
            };
            if key == "thickness" {
                thickness = Some(expr::eval_with(&text, &lookup).and_then(|v| v.to_kind(expr::Kind::Length)).map_err(|_| INVALID_VALUES)?);
            }
            *rule.field_mut(key).ok_or(INVALID_VALUES)? = text;
        }
        let rule = Self { rule, unknown: BTreeMap::new() };
        rule.validate()?;
        doc.plastic_values(&vals, &rule.rule).map_err(|_| INVALID_VALUES)?;
        Ok(rule)
    }

    /// The design's rule of the same name when it has one, else a new rule by this name.
    fn recall(&self, pl: &mut Pl, doc: &Document) -> Result<(), &'static str> {
        self.validate()?;
        if !self.unknown.is_empty() {
            return Err("sheet.personal_rules.unsupported");
        }
        let Pl::Rules { pick, name, values, active, loaded } = pl else { return Err(INVALID_VALUES) };
        let rules = doc.plastic_rules();
        *pick = rules.iter().position(|r| r.name == self.rule.name).unwrap_or(rules.len());
        name.clone_from(&self.rule.name);
        *values = std::iter::once(&self.rule.material).chain(self.rule.fields().map(|(_, text, _)| text)).cloned().collect();
        *active = doc.plastic.active.as_ref() == Some(&self.rule.name);
        // The manager loads a rule's values only when its Rule box changes: these are now its own.
        *loaded = Some(*pick);
        Ok(())
    }
}

/// The section above the Plastic Rules manager's fields.
pub(crate) fn rows(host: &mut impl crate::dialogs::tool_body::ToolBody, d: &mut Dialog, library: &mut Library, doc: &Document) {
    personal_rules::rows(host, d, library, doc);
}

pub(crate) fn name_prompt_open(dialog: Option<&Dialog>) -> bool {
    personal_rules::name_prompt_open::<Rule>(dialog)
}

pub(crate) fn name_prompt(ctx: &egui::Context, d: &mut Dialog, library: &mut Library, doc: &Document) -> bool {
    personal_rules::name_prompt(ctx, d, library, doc)
}
