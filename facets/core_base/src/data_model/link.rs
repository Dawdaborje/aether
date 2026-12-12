//! Putting a plugin's `extends` and `inherits` models together with the other plugins' models.
//!
//! The loader hands over a plugin's models as written plus the models of the plugins it depends
//! on (`foreign`, keyed `plugin.model`, each plugin's own `inherits` already resolved). Two views
//! come out of the same input:
//!
//! * [`for_planning`]: what the planner applies. A child is a whole model with its own table; an
//!   extender is its own fields on the owner's table.
//! * [`effective`]: what the plugin's code sees. A child is the same whole model; an extender is
//!   the owner's fields followed by its own (see [`super::extend::merged`]).

use std::collections::HashMap;

use super::definition::ModelDef;
use super::{extend, inherit};

/// Models of other plugins, by `plugin.model`, each already resolved within its own plugin.
pub type Foreign = HashMap<String, ModelDef>;

/// A plugin's models resolved within one plugin: every `inherits` turned into a whole model.
/// For the models of a plugin that others depend on; a parent in yet another plugin is refused
/// (a chain across three plugins is not supported yet).
pub fn resolved_alone(plugin: &str, models: &[ModelDef]) -> Result<Vec<ModelDef>, String> {
    inherit::resolve_inherits(plugin, models, &|_| None).map_err(|error| match error {
        inherit::InheritError::UnknownParent { model, parent } => {
            format!("`{plugin}.{model}` inherits `{parent}`, which is in another plugin: a chain of inheritance across plugins is not supported yet")
        }
        other => other.to_string(),
    })
}

/// Each `extends`/`inherits` must name a model of a plugin listed in `dependencies`; an
/// extender must name another plugin's model.
fn links(plugin: &str, dependencies: &[String], models: &[ModelDef]) -> Result<(), String> {
    for model in models {
        for (key, target) in [("extends", &model.extends), ("inherits", &model.inherits)] {
            let Some(target) = target else { continue };
            let Some((other, _)) = target.split_once('.') else { continue };
            if other == plugin {
                if key == "extends" {
                    return Err(format!("`{}` extends `{target}`, a model of its own plugin: put the fields on that model", model.name));
                }
                continue;
            }
            if !dependencies.iter().any(|dependency| dependency == other) {
                return Err(format!(
                    "`{}` {key} `{target}`, so `{other}` must be listed under `dependencies` in plugin.toml",
                    model.name
                ));
            }
        }
    }
    Ok(())
}

fn each_extender(
    models: Vec<ModelDef>,
    foreign: &Foreign,
    view: impl Fn(&ModelDef, &str, Option<&ModelDef>) -> Result<ModelDef, extend::ExtendError>,
) -> Result<Vec<ModelDef>, String> {
    models
        .into_iter()
        .map(|model| match model.extends.clone() {
            None => Ok(model),
            Some(owner_key) => view(&model, &owner_key, foreign.get(&owner_key)).map_err(|error| error.to_string()),
        })
        .collect()
}

fn resolved(plugin: &str, dependencies: &[String], models: &[ModelDef], foreign: &Foreign) -> Result<Vec<ModelDef>, String> {
    links(plugin, dependencies, models)?;
    let lookup = |key: &str| foreign.get(key).cloned();
    inherit::resolve_inherits(plugin, models, &lookup).map_err(|error| error.to_string())
}

/// The models to hand the planner for `plugin`.
pub fn for_planning(plugin: &str, dependencies: &[String], models: &[ModelDef], foreign: &Foreign) -> Result<Vec<ModelDef>, String> {
    each_extender(resolved(plugin, dependencies, models, foreign)?, foreign, extend::planning_def)
}

/// The models `plugin`'s code works with.
pub fn effective(plugin: &str, dependencies: &[String], models: &[ModelDef], foreign: &Foreign) -> Result<Vec<ModelDef>, String> {
    each_extender(resolved(plugin, dependencies, models, foreign)?, foreign, extend::merged)
}

/// Whether `models` need anything from other plugins (so the loader can skip all of this).
pub fn needs_foreign(models: &[ModelDef]) -> bool {
    models.iter().any(|model| {
        model.extends.is_some() || model.inherits.as_deref().is_some_and(|parent| !parent.is_empty())
    })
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

    fn foreign() -> Foreign {
        let note = def(json!({
            "model_id": "mdl_aaaaaaaaaa", "name": "note", "extensible": true, "title_field": "title",
            "fields": [
                { "id": "fld_aaaaaaaaaa", "name": "title", "type": "string", "required": true },
                { "id": "fld_bbbbbbbbbb", "name": "body", "type": "text" }
            ]
        }));
        Foreign::from([("notes_base.note".to_string(), note)])
    }

    fn mine() -> Vec<ModelDef> {
        vec![
            def(json!({ "name": "note_extra", "extends": "notes_base.note", "fields": [{ "name": "priority", "type": "int", "default": 0 }] })),
            def(json!({ "name": "task", "inherits": "notes_base.note", "fields": [{ "name": "due", "type": "date" }] })),
        ]
    }

    fn deps() -> Vec<String> {
        vec!["notes_base".into()]
    }

    #[test]
    fn planning_gets_the_extender_on_the_owners_table_and_the_child_whole() {
        let planned = for_planning("notes_plus", &deps(), &mine(), &foreign()).unwrap();
        assert_eq!(planned[0].model_id.as_deref(), Some("mdl_aaaaaaaaaa"), "the extender sits on the owner's table");
        assert_eq!(planned[0].fields.len(), 1, "and plans only its own field");
        assert_eq!(planned[1].fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["title", "body", "due"]);
        assert_ne!(planned[1].model_id.as_deref(), Some("mdl_aaaaaaaaaa"), "the child keeps its own table");
    }

    #[test]
    fn the_extenders_code_sees_the_owners_fields_too() {
        let seen = effective("notes_plus", &deps(), &mine(), &foreign()).unwrap();
        assert_eq!(seen[0].fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["title", "body", "priority"]);
        assert_eq!(seen[0].model_id.as_deref(), Some("mdl_aaaaaaaaaa"));
        assert_eq!(seen[1].name, "task");
    }

    #[test]
    fn the_other_plugin_must_be_a_dependency() {
        let error = for_planning("notes_plus", &[], &mine(), &foreign()).unwrap_err();
        assert!(error.contains("`notes_base` must be listed under `dependencies`"), "{error}");
    }

    #[test]
    fn an_extender_of_its_own_plugin_is_refused_and_a_closed_owner_too() {
        let own = vec![def(json!({ "name": "x", "extends": "notes_plus.note", "fields": [] }))];
        assert!(for_planning("notes_plus", &deps(), &own, &foreign()).unwrap_err().contains("its own plugin"));
        let mut closed = foreign();
        closed.get_mut("notes_base.note").unwrap().extensible = false;
        let error = for_planning("notes_plus", &deps(), &mine(), &closed).unwrap_err();
        assert!(error.contains("not `extensible`"), "{error}");
    }

    #[test]
    fn a_model_that_needs_nothing_is_left_alone() {
        let plain = vec![def(json!({ "name": "plain", "fields": [{ "name": "a", "type": "string" }] }))];
        assert!(!needs_foreign(&plain));
        assert!(needs_foreign(&mine()));
        assert_eq!(for_planning("p", &[], &plain, &Foreign::new()).unwrap(), plain);
    }

    #[test]
    fn a_parent_that_inherits_across_plugins_is_explained() {
        let child = vec![def(json!({ "name": "c", "inherits": "other.base", "fields": [] }))];
        let error = resolved_alone("p", &child).unwrap_err();
        assert!(error.contains("not supported yet"), "{error}");
    }
}
