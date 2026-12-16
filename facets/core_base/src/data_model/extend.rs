//! `extends`: a model that adds fields to another plugin's model.
//!
//! The extender has no table. Its fields are columns of the owner's table, stored under the
//! extender's own field ids, so they cannot collide with the owner's columns or another
//! extender's. Two views of that one table exist:
//!
//! * [`merged`]: what the *extender's code* sees: the owner's fields, then its own. A field of
//!   the extender named like an owner field shadows it in this view (the data stays apart, by id).
//! * [`planning_def`]: what the *planner* applies for the extender: only its own fields, on the
//!   owner's table. The owner's own plan never looks at them, so an upgrade of the owner leaves
//!   them alone.
//!
//! The owner's code keeps decoding with the owner's own model, so it never sees extender columns.

use super::definition::ModelDef;

/// Why an extender could not be put on its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtendError {
    /// `extends` names a model nobody provided.
    UnknownOwner { model: String, owner: String },
    /// The owner did not say `"extensible": true`.
    NotExtensible { model: String, owner: String },
    /// An extender field has the id of an owner field.
    IdTaken { model: String, field: String },
}

impl std::fmt::Display for ExtendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownOwner { model, owner } => write!(f, "`{model}` extends `{owner}`, which is not a model"),
            Self::NotExtensible { model, owner } => write!(f, "`{model}` extends `{owner}`, which is not `extensible`"),
            Self::IdTaken { model, field } => write!(f, "`{model}.{field}` has the id of a field of the model it extends"),
        }
    }
}

impl std::error::Error for ExtendError {}

fn check(extender: &ModelDef, owner_key: &str, owner: Option<&ModelDef>) -> Result<(), ExtendError> {
    let Some(owner) = owner else {
        return Err(ExtendError::UnknownOwner { model: extender.name.clone(), owner: owner_key.to_string() });
    };
    if !owner.extensible {
        return Err(ExtendError::NotExtensible { model: extender.name.clone(), owner: owner_key.to_string() });
    }
    for field in &extender.fields {
        if field.id.is_some() && owner.fields.iter().any(|own| own.id == field.id) {
            return Err(ExtendError::IdTaken { model: extender.name.clone(), field: field.name.clone() });
        }
    }
    Ok(())
}

/// The model an extender's code works with: `extender` (a model with `extends`) on top of
/// `owner`, which the caller found under `owner_key` (`plugin.model`). Same table as the owner.
pub fn merged(extender: &ModelDef, owner_key: &str, owner: Option<&ModelDef>) -> Result<ModelDef, ExtendError> {
    check(extender, owner_key, owner)?;
    let owner = owner.expect("checked");
    let mut out = owner.clone();
    for field in &mut out.fields {
        if extender.fields.iter().any(|own| own.name == field.name) {
            field.deprecated = true;
        }
    }
    out.fields.extend(extender.fields.iter().cloned());
    out.name = extender.name.clone();
    out.label = extender.label.clone().or(out.label);
    out.plural_label = extender.plural_label.clone().or(out.plural_label);
    out.extensible = false;
    out.extends = None;
    out.import = None;
    out.export = false;
    Ok(out)
}

/// What the planner applies for an extender: its own fields, on the owner's table.
pub fn planning_def(extender: &ModelDef, owner_key: &str, owner: Option<&ModelDef>) -> Result<ModelDef, ExtendError> {
    check(extender, owner_key, owner)?;
    let mut out = extender.clone();
    out.model_id = owner.expect("checked").model_id.clone();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_model::definition::sync_ids;
    use serde_json::{Value, json};

    fn def(value: Value) -> ModelDef {
        let mut model: ModelDef = serde_json::from_value(value).unwrap();
        sync_ids(&mut model);
        model
    }

    fn owner(extensible: bool) -> ModelDef {
        def(json!({
            "model_id": "mdl_aaaaaaaaaa", "name": "note", "extensible": extensible, "label": "Note",
            "fields": [
                { "id": "fld_aaaaaaaaaa", "name": "title", "type": "string" },
                { "id": "fld_bbbbbbbbbb", "name": "priority", "type": "string" }
            ],
            "checks": [{ "require": { "title": { "null": false } }, "message": "needs a title" }]
        }))
    }

    fn extender() -> ModelDef {
        def(json!({
            "name": "note_extra", "extends": "notes.note",
            "fields": [{ "name": "score", "type": "int", "default": 0 }]
        }))
    }

    #[test]
    fn the_extenders_view_is_the_owners_fields_then_its_own_on_the_owners_table() {
        let owner = owner(true);
        let extender = extender();
        let view = merged(&extender, "notes.note", Some(&owner)).unwrap();
        let names: Vec<_> = view.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["title", "priority", "score"]);
        assert_eq!(view.model_id, owner.model_id, "same table");
        assert_eq!(view.name, "note_extra");
        assert_eq!(view.checks, owner.checks, "the owner's checks still apply to its rows");
        assert!(view.extends.is_none());
    }

    #[test]
    fn an_extender_field_of_the_owners_name_shadows_it_in_the_extenders_view() {
        let owner = owner(true);
        let extender = def(json!({ "name": "note_extra", "extends": "notes.note", "fields": [{ "name": "priority", "type": "int", "default": 0 }] }));
        let view = merged(&extender, "notes.note", Some(&owner)).unwrap();
        let live: Vec<_> = view.live_fields().filter(|f| f.name == "priority").collect();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].id, extender.fields[0].id, "the extender's own column wins");
        assert!(view.fields.iter().any(|f| f.id.as_deref() == Some("fld_bbbbbbbbbb") && f.deprecated));
    }

    #[test]
    fn the_owner_must_exist_and_allow_it() {
        let extender = extender();
        assert_eq!(
            merged(&extender, "notes.note", None).unwrap_err(),
            ExtendError::UnknownOwner { model: "note_extra".into(), owner: "notes.note".into() }
        );
        assert_eq!(
            merged(&extender, "notes.note", Some(&owner(false))).unwrap_err(),
            ExtendError::NotExtensible { model: "note_extra".into(), owner: "notes.note".into() }
        );
    }

    #[test]
    fn an_extender_field_cannot_take_an_owner_field_id() {
        let extender = def(json!({ "name": "note_extra", "extends": "notes.note", "fields": [{ "id": "fld_aaaaaaaaaa", "name": "score", "type": "int" }] }));
        assert_eq!(
            planning_def(&extender, "notes.note", Some(&owner(true))).unwrap_err(),
            ExtendError::IdTaken { model: "note_extra".into(), field: "score".into() }
        );
    }

    #[test]
    fn the_plan_is_the_extenders_own_fields_on_the_owners_table() {
        let owner = owner(true);
        let extender = extender();
        let plan = planning_def(&extender, "notes.note", Some(&owner)).unwrap();
        assert_eq!(plan.model_id, owner.model_id);
        let names: Vec<_> = plan.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["score"]);
        assert_eq!(plan.extends.as_deref(), Some("notes.note"), "still marked as an extender");
    }
}
