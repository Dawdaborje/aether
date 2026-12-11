//! `inherits`: a model built from another model.
//!
//! The child keeps its own table. [`resolve_inherits`] turns it into an ordinary [`ModelDef`]
//! (the parent's fields with their ids, then the child's own) before the model is validated,
//! planned or decoded, so nothing downstream knows about inheritance. Resolving again after the
//! parent changed is what makes a child follow its parent.

use super::definition::ModelDef;

/// Why a model could not be resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InheritError {
    /// `inherits` names a model nobody provided.
    UnknownParent { model: String, parent: String },
    /// Models of one plugin inherit from each other in a circle (`a.x`, `a.y`, `a.x`).
    Cycle(Vec<String>),
    /// The child declares an inherited field with another type.
    Retyped { model: String, field: String },
    /// The child hides or shows an inherited field itself; only the parent decides.
    Removed { model: String, field: String },
    /// The child adds a field named like an inherited one, under a different id.
    NameTaken { model: String, field: String },
}

impl std::fmt::Display for InheritError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownParent { model, parent } => write!(f, "`{model}` inherits `{parent}`, which is not a model"),
            Self::Cycle(path) => write!(f, "models inherit each other in a circle: {}", path.join(" -> ")),
            Self::Retyped { model, field } => write!(f, "`{model}.{field}` is inherited: a child cannot change its type"),
            Self::Removed { model, field } => write!(f, "`{model}.{field}` is inherited: only the parent can hide it"),
            Self::NameTaken { model, field } => write!(f, "`{model}.{field}` is the name of an inherited field with another id"),
        }
    }
}

impl std::error::Error for InheritError {}

/// Every model of `models` (all belonging to `plugin`) with `inherits` resolved. A parent of
/// the same plugin is found in `models`; any other `plugin.model` is asked of `parent_of`,
/// which must return it already resolved.
pub fn resolve_inherits(
    plugin: &str,
    models: &[ModelDef],
    parent_of: &dyn Fn(&str) -> Option<ModelDef>,
) -> Result<Vec<ModelDef>, InheritError> {
    models
        .iter()
        .map(|model| resolve_one(plugin, model, models, parent_of, &mut Vec::new()))
        .collect()
}

fn resolve_one(
    plugin: &str,
    model: &ModelDef,
    models: &[ModelDef],
    parent_of: &dyn Fn(&str) -> Option<ModelDef>,
    trail: &mut Vec<String>,
) -> Result<ModelDef, InheritError> {
    let Some(target) = &model.inherits else {
        return Ok(model.clone());
    };
    let here = format!("{plugin}.{}", model.name);
    if let Some(at) = trail.iter().position(|seen| *seen == here) {
        let mut path = trail[at..].to_vec();
        path.push(here);
        return Err(InheritError::Cycle(path));
    }
    trail.push(here);
    let parent = match target.split_once('.') {
        Some((owner, name)) if owner == plugin => match models.iter().find(|other| other.name == name) {
            Some(parent) => Some(resolve_one(plugin, parent, models, parent_of, trail)?),
            None => None,
        },
        _ => parent_of(target),
    };
    trail.pop();
    let parent = parent.ok_or_else(|| InheritError::UnknownParent {
        model: model.name.clone(),
        parent: target.clone(),
    })?;

    let inherited = parent.fields.len();
    let mut fields = parent.fields.clone();
    let mut added = Vec::new();
    for own in &model.fields {
        let name = || (model.name.clone(), own.name.clone());
        match fields[..inherited].iter().position(|f| f.id.is_some() && f.id == own.id) {
            // The child restates an inherited field: it may change the default, label and help.
            Some(at) => {
                let field = &mut fields[at];
                if field.kind != own.kind {
                    let (model, field) = name();
                    return Err(InheritError::Retyped { model, field });
                }
                if own.deprecated && !field.deprecated {
                    let (model, field) = name();
                    return Err(InheritError::Removed { model, field });
                }
                if own.default.is_some() {
                    field.default = own.default.clone();
                }
                if own.label.is_some() {
                    field.label = own.label.clone();
                }
                if own.help.is_some() {
                    field.help = own.help.clone();
                }
            }
            None if parent.fields.iter().any(|f| f.name == own.name) => {
                let (model, field) = name();
                return Err(InheritError::NameTaken { model, field });
            }
            None => added.push(own.clone()),
        }
    }
    fields.extend(added);

    // The parent's looks are a default; chatter, history, checks, indexes and import stay the
    // child's own (empty unless it sets them).
    let mut out = model.clone();
    out.inherits = None;
    out.fields = fields;
    out.label = out.label.or(parent.label);
    out.plural_label = out.plural_label.or(parent.plural_label);
    out.icon = out.icon.or(parent.icon);
    out.title_field = out.title_field.or(parent.title_field);
    out.title_template = out.title_template.or(parent.title_template);
    out.view = out.view.or(parent.view);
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

    fn note() -> ModelDef {
        def(json!({
            "model_id": "mdl_aaaaaaaaaa", "name": "note", "label": "Note", "title_field": "title",
            "fields": [
                { "id": "fld_aaaaaaaaaa", "name": "title", "type": "string", "required": true },
                { "id": "fld_bbbbbbbbbb", "name": "status", "type": "string", "default": "draft" }
            ],
            "chatter": { "enabled": true },
            "checks": [{ "require": { "title": { "null": false } }, "message": "needs a title" }]
        }))
    }

    fn none(_: &str) -> Option<ModelDef> {
        None
    }

    fn task() -> ModelDef {
        def(json!({
            "name": "task", "inherits": "notes.note",
            "fields": [{ "name": "due", "type": "date" }]
        }))
    }

    fn resolve_task(child: ModelDef) -> Result<ModelDef, InheritError> {
        let parent = note();
        let lookup = move |name: &str| (name == "notes.note").then(|| parent.clone());
        Ok(resolve_inherits("tasks", &[child], &lookup)?.remove(0))
    }

    #[test]
    fn child_gets_parent_fields_with_same_ids() {
        let parent = note();
        let child = resolve_task(task()).unwrap();
        let names: Vec<_> = child.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["title", "status", "due"]);
        assert_eq!(child.fields[0].id, parent.fields[0].id);
        assert_eq!(child.fields[1].id, parent.fields[1].id);
        assert!(child.inherits.is_none(), "resolved");
        assert_eq!(child.title_field.as_deref(), Some("title"), "falls back to the parent's");
        assert_eq!(child.label.as_deref(), Some("Note"));
    }

    #[test]
    fn child_may_change_a_default() {
        let mut child = task();
        child.fields.insert(0, def(json!({ "name": "x", "fields": [{ "name": "status", "type": "string", "default": "todo" }] })).fields.remove(0));
        child.fields[0].id = note().fields[1].id.clone();
        let resolved = resolve_task(child).unwrap();
        let status = resolved.fields.iter().find(|f| f.name == "status").unwrap();
        assert_eq!(status.default, Some(json!("todo")));
        assert_eq!(status.id, note().fields[1].id);
        assert_eq!(resolved.fields.iter().filter(|f| f.name == "status").count(), 1);
    }

    #[test]
    fn child_cannot_retype_an_inherited_field() {
        let mut child = task();
        let mut status = def(json!({ "name": "x", "fields": [{ "name": "status", "type": "int" }] })).fields.remove(0);
        status.id = note().fields[1].id.clone();
        child.fields.push(status);
        let error = resolve_task(child).unwrap_err();
        assert_eq!(error, InheritError::Retyped { model: "task".into(), field: "status".into() });
    }

    #[test]
    fn child_cannot_hide_an_inherited_field_and_cannot_reuse_its_name() {
        let mut hide = task();
        let mut status = def(json!({ "name": "x", "fields": [{ "name": "status", "type": "string", "deprecated": true }] })).fields.remove(0);
        status.id = note().fields[1].id.clone();
        hide.fields.push(status);
        assert_eq!(resolve_task(hide).unwrap_err(), InheritError::Removed { model: "task".into(), field: "status".into() });
        let reuse = def(json!({ "name": "task", "inherits": "notes.note", "fields": [{ "name": "status", "type": "string" }] }));
        assert_eq!(resolve_task(reuse).unwrap_err(), InheritError::NameTaken { model: "task".into(), field: "status".into() });
    }

    #[test]
    fn a_hidden_parent_field_is_hidden_in_the_child() {
        let mut parent = note();
        parent.fields[1].deprecated = true;
        let lookup = move |name: &str| (name == "notes.note").then(|| parent.clone());
        let child = resolve_inherits("tasks", &[task()], &lookup).unwrap().remove(0);
        assert!(child.fields.iter().find(|f| f.name == "status").unwrap().deprecated);
    }

    #[test]
    fn a_cycle_is_refused_naming_the_models() {
        let a = def(json!({ "name": "a", "inherits": "p.b", "fields": [] }));
        let b = def(json!({ "name": "b", "inherits": "p.a", "fields": [] }));
        let InheritError::Cycle(path) = resolve_inherits("p", &[a, b], &none).unwrap_err() else {
            panic!("expected a cycle");
        };
        assert_eq!(path, ["p.a", "p.b", "p.a"]);
    }

    #[test]
    fn chatter_and_history_are_not_inherited() {
        let child = resolve_task(task()).unwrap();
        assert!(child.chatter.is_none() && child.history.is_none());
        assert!(child.checks.is_empty() && child.indexes.is_empty() && child.unique_when.is_empty());
    }

    #[test]
    fn an_unknown_parent_is_named_and_a_model_of_the_same_plugin_is_found() {
        let error = resolve_inherits("tasks", &[task()], &none).unwrap_err();
        assert_eq!(error, InheritError::UnknownParent { model: "task".into(), parent: "notes.note".into() });
        let local = def(json!({ "name": "sub", "inherits": "tasks.task", "fields": [{ "name": "extra", "type": "string" }] }));
        let lookup = |name: &str| (name == "notes.note").then(note);
        let resolved = resolve_inherits("tasks", &[local, task()], &lookup).unwrap();
        let names: Vec<_> = resolved[0].fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["title", "status", "due", "extra"], "grandparent fields come first");
    }

    #[test]
    fn a_model_without_inherits_is_returned_unchanged() {
        let plain = note();
        assert_eq!(resolve_inherits("notes", &[plain.clone()], &none).unwrap(), [plain]);
    }
}
