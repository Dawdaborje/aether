//! Reading the models a plugin extends or inherits from the catalog, so install and upgrade can
//! plan them (the rules are in `data_model::link`).

use std::collections::HashMap;

use surrealdb::{Surreal, engine::any::Any as Client};

use crate::data_model::{
    ModelDef,
    apply::{AppliedModel, Plan, plan_models},
    link::{self, Foreign},
};

/// The models of `dependencies`, at the versions in `versions` (plugin to version), by
/// `plugin.model`. Caller must be on the core database. A dependency with no known version is
/// left out: the link to it then fails with "not a model".
pub async fn foreign_models(
    core: &Surreal<Client>,
    dependencies: &[String],
    versions: &HashMap<String, String>,
) -> Result<Foreign, String> {
    let mut found = Foreign::new();
    for dependency in dependencies {
        let Some(version) = versions.get(dependency) else { continue };
        let models = super::model_edit::models_of_version(core, dependency, version)
            .await
            .map_err(|error| format!("models of `{dependency}`: {error}"))?;
        for model in link::resolved_alone(dependency, &models)? {
            found.insert(format!("{dependency}.{}", model.name), model);
        }
    }
    Ok(found)
}

/// What installed plugins whose models inherit or extend `owner` need once `owner` is at the
/// versions in `versions`: a child follows its parent, so a new parent field is a new column and a
/// retype its data cannot take is a blocker. Caller must pass the core database and the
/// organization's. Plugins that link to nothing are skipped.
pub async fn follow_plans(
    core: &Surreal<Client>,
    org: &Surreal<Client>,
    owner: &str,
    versions: &HashMap<String, String>,
) -> Result<Vec<Vec<(Plan, Option<AppliedModel>)>>, String> {
    let mut all = Vec::new();
    let dependents = super::uninstall::dependents_of(org, owner).await.map_err(|error| error.to_string())?;
    for dependent in dependents {
        let Some(version) = versions.get(&dependent) else { continue };
        let models = super::model_edit::models_of_version(core, &dependent, version)
            .await
            .map_err(|error| format!("models of `{dependent}`: {error}"))?;
        if !link::needs_foreign(&models) {
            continue;
        }
        let dependencies = super::uninstall::dependencies_of(org, &dependent).await.map_err(|error| error.to_string())?;
        let defs = planning_models(core, &dependent, &dependencies, models, versions).await?;
        let plans = plan_models(org, &dependent, &defs).await.map_err(|error| error.to_string())?;
        all.push(plans);
    }
    Ok(all)
}

/// `models` of `plugin` as the planner must apply them: untouched when they need nothing from
/// other plugins, otherwise children whole and extenders on their owner's table.
pub async fn planning_models(
    core: &Surreal<Client>,
    plugin: &str,
    dependencies: &[String],
    models: Vec<ModelDef>,
    versions: &HashMap<String, String>,
) -> Result<Vec<ModelDef>, String> {
    if !link::needs_foreign(&models) {
        return Ok(models);
    }
    let foreign = foreign_models(core, dependencies, versions).await?;
    link::for_planning(plugin, dependencies, &models, &foreign)
}
