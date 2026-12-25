//! `automation::run` and `automation::simulate`: the kernel commands that need the plugin which
//! owns the record.

use serde_json::{Map, Value, json};

use crate::data_model::automations::{Action, AutomationDef, Channel, Trigger, missing_templates, parse_saved};
use crate::kernel::host::automation::automation_context;
use crate::kernel::{PluginHostContext, kernel_command};
use crate::plugin_manager::api::{host_for_automation, host_for_user};
use crate::state::AppState;

use super::dispatch::{self, Row, Stored};
use super::place::{Bound, Company};
use super::run;
use crate::kernel::host::guard::current_scope;
use super::fill;

fn text<'a>(payload: &'a Value, key: &str) -> Result<&'a str, String> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("`{key}` is required"))
}

pub async fn command(
    state: &AppState,
    org_db: &str,
    user: &str,
    command: &str,
    payload: &Value,
) -> Result<Value, String> {
    if command == "automation::sources" {
        return super::sources::sources(state, org_db, user, payload).await;
    }
    if command == "automation::save" {
        return checked(state, org_db, user, payload).await;
    }
    let db = state.org(org_db).await.map_err(|error| error.to_string())?;
    // A definition not saved yet is tried as the person would save it, and nothing is written.
    let draft = payload.get("draft").filter(|_| command == "automation::simulate");
    let (stored, enabled) = match draft {
        Some(draft) => {
            let mut stored: Stored = serde_json::from_value(checked(state, org_db, user, draft).await?)
                .map_err(|error| error.to_string())?;
            stored.creator = Some(user.to_string());
            (stored, Vec::new())
        }
        None => {
            let (plugin, name) = (text(payload, "plugin")?, text(payload, "name")?);
            let mut response = db
                .query(
                    "SELECT plugin, name, model, model_table, version, body, creator, scope FROM automation_definitions \
                     WHERE plugin = $plugin AND name = $name AND active = true;\
                     SELECT VALUE enabled FROM type::record('automation_state', [$plugin, $name]);",
                )
                .bind(("plugin", plugin.to_string()))
                .bind(("name", name.to_string()))
                .await
                .and_then(|response| response.check())
                .map_err(|error| error.to_string())?;
            let stored: Vec<Stored> = response.take(0).map_err(|error| error.to_string())?;
            let enabled: Vec<bool> = response.take(1).map_err(|error| error.to_string())?;
            let stored = stored.into_iter().next().ok_or_else(|| format!("there is no automation `{plugin}.{name}`"))?;
            (stored, enabled)
        }
    };
    let (plugin, name) = (stored.plugin.as_str(), stored.name.as_str());
    // A run or preview of someone else's, or of one a plugin ships, is an administrator's.
    let own = stored.creator.as_deref() == Some(user);
    if !own && (command == "automation::simulate" || stored.creator.is_some()) {
        let roles = crate::roles::roles_of(&db, user).await.map_err(|error| error.to_string())?;
        if !roles.iter().any(|role| role == "org_admin") {
            return Err(format!("`{plugin}.{name}` is for the person who saved it"));
        }
    }
    let mut definition =
        AutomationDef::stored(&stored.model, &stored.model_table, &stored.version, stored.body.clone())?;
    definition.creator.clone_from(&stored.creator);

    // Records are picked as the person: nobody runs or previews on what they cannot read.
    let request = format!("automation-{command}");
    let (_, person) = host_for_user(state, org_db, user, plugin, &format!("automation:{name}"), &request)
        .await
        .map_err(|error| error.message)?;
    let one = async |id: &str| -> Result<String, String> {
        let reply = kernel_command(&person, "db::get", json!({ "model": definition.model, "id": id }))
            .await
            .map_err(|error| error.to_string())?;
        reply["data"]["id"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| format!("there is no record `{id}`"))
    };

    // Records are those of the company the person is working in.
    let schema = person
        .models
        .get(&definition.model)
        .and_then(|grant| grant.schema.clone())
        .ok_or_else(|| format!("no model `{}`", definition.model))?;
    let key = match &schema.scope {
        Some(spec) => current_scope(&person, spec).await.map_err(|error| error.to_string())?,
        None => None,
    };
    if !Bound::holds(&stored.scope, key.as_deref()) {
        return Err(format!("`{plugin}.{name}` belongs elsewhere: switch to where it was made"));
    }
    let data = super::place::database(state, org_db, &schema, key.as_deref()).await.map_err(|error| error.to_string())?;

    if command == "automation::run" {
        if !definition.on.contains(&Trigger::Manual) {
            return Err(format!("`{plugin}.{name}` cannot be started by hand"));
        }
        if enabled.first() == Some(&false) {
            return Err(format!("`{plugin}.{name}` is switched off"));
        }
        let record = one(text(payload, "record")?).await?;
        // The same road as a write: the outbox, then `when`, the guards and the run log.
        data.query(
            "CREATE automation_outbox SET model = $table, record = $record, op = 'manual', automation = $automation, \
             record_after = (SELECT * FROM ONLY type::record($record)), changed = [], actor = $user, \
             on_behalf_of = $user, depth = 0, chain = [], org = $org, request_id = $request;",
        )
        .bind(("table", stored.model_table.clone()))
        .bind(("record", record))
        .bind(("automation", format!("{plugin}.{name}")))
        .bind(("user", user.to_string()))
        .bind(("org", org_db.to_string()))
        .bind(("request", request))
        .await
        .and_then(|response| response.check())
        .map_err(|error| error.to_string())?;
        return Ok(Value::Null);
    }

    let records = match payload.get("record").and_then(Value::as_str) {
        Some(id) => vec![one(id).await?],
        None => {
            let limit = payload.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 100);
            let mut find = json!({ "model": definition.model, "limit": limit });
            if let Some(filter) = payload.get("filter") {
                find["filter"] = filter.clone();
            }
            let reply = kernel_command(&person, "db::find", find).await.map_err(|error| error.to_string())?;
            reply["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| row["id"].as_str().map(str::to_string))
                .collect()
        }
    };
    let (_, base) = host_for_automation(state, org_db, plugin, "automation", &request)
        .await
        .map_err(|error| error.message)?;
    let ctx = automation_context(&base, &definition, Some(user.to_string()), 1, Vec::new())
        .await
        .map_err(|error| error.to_string())?
        .with_dry_run();
    let company = Company::of(state, org_db, &schema, key.as_deref()).await;
    if let Some(company) = &company {
        company.enter(&ctx);
    }
    let mut told = Vec::new();
    for record in records {
        told.push(preview(state, org_db, &data, company.as_ref(), &ctx, &stored, &definition, user, record).await?);
    }
    Ok(Value::Array(told))
}

/// Check a definition a person wants to save; the kernel writes what this answers.
async fn checked(state: &AppState, org_db: &str, user: &str, payload: &Value) -> Result<Value, String> {
    let (plugin, model) = (text(payload, "plugin")?, text(payload, "model")?);
    // Checked here so a definition without one is told so.
    text(payload, "name")?;
    let (loaded, person) = host_for_user(state, org_db, user, plugin, "automation:save", "automation-save")
        .await
        .map_err(|error| error.message)?;
    let model = loaded
        .models
        .iter()
        .find(|found| found.name == model)
        .ok_or_else(|| format!("`{plugin}` has no model `{model}`"))?;
    // Only these keys: whom it runs for is not the payload's to say.
    let body: Map<String, Value> = ["name", "label", "on", "when", "do", "owner_role"]
        .into_iter()
        .filter_map(|key| Some((key.to_string(), payload.get(key).filter(|value| !value.is_null())?.clone())))
        .collect();
    let roles: Vec<String> = loaded.manifest.roles.iter().map(|role| role.name.clone()).collect();
    // Calls are checked against their action when they run.
    let installed: Vec<String> = payload["do"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|step| Some(step.get("call")?.as_str()?.split_once('.')?.0.to_string()))
        .collect();
    let mut definition = parse_saved(plugin, model, &roles, &installed, Value::Object(body))
        .map_err(|problems| problems.join("; "))?;
    let translator = crate::pages_api::translator_in(state, org_db).await.map_err(|error| error.to_string())?;
    let missing = missing_templates(std::slice::from_ref(&definition), |key| translator.lookup(plugin, key, &[]).is_some());
    if !missing.is_empty() {
        return Err(missing.join("; "));
    }
    definition.creator = Some(user.to_string());
    // Bound to the company they are working in; which one is not the payload's to say either.
    let spec = person.models.get(&definition.model).and_then(|grant| grant.schema.as_ref()).and_then(|schema| schema.scope.clone());
    let scope = match spec {
        Some(spec) if payload["everywhere"] != true => {
            let key = current_scope(&person, &spec).await.map_err(|error| error.to_string())?;
            let key = key.ok_or("no company is selected: choose the company to work in")?;
            Some(Bound { spec, key })
        }
        _ => None,
    };
    let key = scope.as_ref().map(|bound| bound.key.as_str());
    if !super::creator::may(state, org_db, user, plugin, &definition, None, key)
        .await
        .map_err(|error| error.to_string())?
    {
        return Err("you may not read every field `when` tests".into());
    }
    let mut checked = json!({
        "plugin": plugin, "name": definition.name, "model": definition.model,
        "model_table": definition.table, "version": definition.version, "body": definition.body,
    });
    // Left out when there is none: the column stays absent.
    if let Some(scope) = scope {
        checked["scope"] = json!(scope);
    }
    Ok(checked)
}

/// What one run on `record` would do, without doing it.
#[allow(clippy::too_many_arguments)]
async fn preview(
    state: &AppState,
    org_db: &str,
    data: &crate::databases::Db,
    company: Option<&Company>,
    ctx: &PluginHostContext,
    stored: &Stored,
    definition: &AutomationDef,
    user: &str,
    record: String,
) -> Result<Value, String> {
    let schema = ctx
        .models
        .get(&definition.model)
        .and_then(|grant| grant.schema.clone())
        .ok_or_else(|| format!("no model `{}`", definition.model))?;
    let mut response = data
        .query("SELECT * FROM ONLY type::record($record);")
        .bind(("record", record.clone()))
        .await
        .and_then(|response| response.check())
        .map_err(|error| error.to_string())?;
    let snapshot: Option<Value> = response.take(0).map_err(|error| error.to_string())?;
    let row = Row::preview(record.clone(), stored.model_table.clone(), snapshot, user.to_string());
    let matches = dispatch::matches(data, &schema, definition, &row).await?;
    let mut actions = Vec::new();
    if matches {
        let known = run::known_to(ctx, &schema, definition, &record, row.trigger())
            .await
            .map_err(|error| error.to_string())?;
        for action in &definition.actions {
            actions.push(match action {
                Action::Set(values) => {
                    let data = fill(&Value::Object(values.clone()), &known);
                    let tried = kernel_command(
                        ctx,
                        "db::update",
                        json!({ "model": definition.model, "id": record, "data": data }),
                    )
                    .await;
                    match tried {
                        Ok(_) => json!({ "kind": "set", "would": data }),
                        Err(error) => json!({ "kind": "set", "refused": error.to_string() }),
                    }
                }
                Action::Notify { to, text, via, .. } => {
                    let db = state.org(org_db).await.map_err(|error| error.to_string())?;
                    let mut actors = run::recipients(&db, &stored.plugin, to, &known)
                        .await
                        .map_err(|error| error.to_string())?;
                    if let Some(company) = company {
                        actors = company.members(state, org_db, &stored.plugin, actors).await;
                    }
                    let channels: Vec<&str> = via
                        .iter()
                        .map(|channel| match channel {
                            Channel::App => "app",
                            Channel::Email => "email",
                        })
                        .collect();
                    match run::words(state, org_db, &stored.plugin, text, &known).await {
                        Err(ended) => json!({ "kind": "notify", "refused": ended.message() }),
                        Ok((title, body)) => {
                            let mut would = json!({ "to": actors, "via": channels, "title": title, "body": body });
                            if via.contains(&Channel::Email) {
                                let core = state.core().await.map_err(|error| error.to_string())?;
                                // A count, not the addresses: a member may dry-run their own draft.
                                let mut emails = 0;
                                for actor in &actors {
                                    emails += usize::from(crate::member_mail::email_for_user(&core, actor).await.is_some());
                                }
                                would["emails"] = json!(emails);
                            }
                            json!({ "kind": "notify", "would": would })
                        }
                    }
                }
                Action::Call { action, with } => {
                    let with: Map<String, Value> =
                        with.iter().map(|(key, value)| (key.clone(), fill(value, &known))).collect();
                    json!({ "kind": "call", "would": { "action": action, "with": with } })
                }
                Action::Assign { field, from_role, .. } => {
                    json!({ "kind": "assign", "would": { "field": field, "from_role": from_role } })
                }
                Action::Repeat(repeat) => {
                    let today = super::repeat::today(state, org_db, chrono::Utc::now()).await;
                    match super::repeat::first(repeat, today) {
                        Some(next) => json!({ "kind": "repeat", "would": { "next": next.to_string(), "copy": repeat.copy } }),
                        None => json!({ "kind": "repeat", "refused": "ended" }),
                    }
                }
            });
        }
    }
    Ok(json!({ "record": record, "matches": matches, "actions": actions }))
}
