//! Who may answer a step, and who never may.

use std::collections::{HashMap, HashSet};

use serde_json::Value;
use sha2::{Digest, Sha256};
use surrealdb::types::SurrealValue;

use crate::automation::place::Company;
use crate::automation::run::holders;
use crate::data_model::ModelSchema;
use crate::data_model::rules::{Approval, ApprovalStep, Approver, OnTimeout, qualify};
use crate::databases::Db;

use super::{Case, Refusal, Request, notify::flag};

/// A hash of a stored record's field values (the kernel's own columns left out), the same whatever order they come in.
pub(super) fn version_of(schema: &ModelSchema, stored: &Value) -> String {
    let mut fields: Vec<(&str, &Value)> = schema
        .fields()
        .filter_map(|field| schema.column_id(&field.name).ok())
        .filter_map(|column| Some((column, stored.get(column).filter(|value| !value.is_null())?)))
        .collect();
    fields.sort_by_key(|(column, _)| *column);
    let text = serde_json::to_string(&fields).unwrap_or_default();
    Sha256::digest(text.as_bytes()).iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

/// The requester, the record's creator and its last editor. `opening` is the request id of the write that asked, which
/// is the requester's own and not an edit; none after a change, whose author is then the last editor.
///
/// shortcut: reads the audit rows of the whole model's table, index them by record when that gets slow.
pub(super) async fn barred(
    data: &Db,
    table: &str,
    record: &str,
    requester: &str,
    opening: Option<&str>,
) -> Result<Vec<String>, surrealdb::Error> {
    #[derive(serde::Deserialize, SurrealValue)]
    struct Write {
        who: Option<String>,
    }
    let wrote = "SELECT on_behalf_of ?? actor_id AS who, date_created FROM data_access WHERE table_name = $table \
                 AND operation NOT IN ['read', 'raw', 'delete'] AND record_ids CONTAINS type::record($record)";
    let mut response = data
        .query(format!(
            "{wrote} ORDER BY date_created ASC LIMIT 1; {wrote} AND request_id != $opening ORDER BY date_created DESC LIMIT 1;"
        ))
        .bind(("table", table.to_string()))
        .bind(("record", record.to_string()))
        .bind(("opening", opening.unwrap_or_default().to_string()))
        .await?
        .check()?;
    let (first, last): (Vec<Write>, Vec<Write>) = (response.take(0)?, response.take(1)?);
    let mut people: Vec<String> =
        std::iter::once(requester.to_string()).chain(first.into_iter().chain(last).filter_map(|write| write.who)).collect();
    people.sort();
    people.dedup();
    Ok(people)
}

impl Case<'_> {
    /// Those of `people` who are active in the organization and let into the record's company.
    pub(super) async fn let_in(&self, request: &Request, mut people: Vec<String>) -> Result<Vec<String>, Refusal> {
        people.sort();
        people.dedup();
        let mut response = self
            .org
            .query("SELECT VALUE core_user_id FROM org_users WHERE core_user_id IN $people AND is_active != false AND deleted_at = NONE;")
            .bind(("people", people))
            .await?
            .check()?;
        let mut people: Vec<String> = response.take(0)?;
        people.sort();
        people.dedup();
        match Company::of(self.state, self.org_db, &self.model.schema, self.scope.as_deref()).await {
            Some(company) => Ok(company.members(self.state, self.org_db, &request.plugin, people).await),
            None => Ok(people),
        }
    }

    /// The people the step names (and, once it is late, the ones it escalates to), whatever bars or replaces them.
    pub(super) async fn named(
        &self,
        request: &Request,
        step: &ApprovalStep,
        approval: &Approval,
        values: &Value,
    ) -> Result<Vec<String>, Refusal> {
        let escalated = match &approval.on_timeout {
            OnTimeout::Escalate(more) if request.escalated => more.as_slice(),
            _ => &[],
        };
        let mut people = Vec::new();
        for approver in step.approvers.iter().chain(escalated) {
            match approver {
                Approver::Role(role) => people.extend(holders(&self.org, &qualify(&request.plugin, role)).await?),
                Approver::Field(field) => people.extend(values.get(field).and_then(Value::as_str).map(str::to_string)),
                Approver::User(user) => people.push(user.clone()),
            }
        }
        people.retain(|person| !person.is_empty());
        people.sort();
        people.dedup();
        Ok(people)
    }

    /// Who may answer the step now: `(person, whose place they have)`. Places handed over and people away are
    /// followed to who answers for them; the barred, those who already answered and those outside are left out, and so
    /// is a place whose owner is one of those: nobody picks who answers for a place they may not use. `just`: people
    /// whose answer is being written.
    pub(super) async fn approvers(
        &self,
        request: &Request,
        step: &ApprovalStep,
        approval: &Approval,
        values: &Value,
        just: &[String],
    ) -> Result<Vec<(String, String)>, Refusal> {
        let named = self.named(request, step, approval, values).await?;
        let mut next: HashMap<String, String> = away(&self.org).await?;
        next.extend(request.handed.iter().cloned());
        let mut out: HashSet<String> = answered(&self.org, &request.id).await?.into_iter().chain(just.iter().cloned()).collect();
        if !flag(self.state, self.org_db, "approval.allow_self").await {
            out.extend(request.barred.iter().cloned());
        }
        let mut found: Vec<(String, String)> = Vec::new();
        for origin in named {
            let person = follow(&next, &origin);
            if !out.contains(&origin) && !out.contains(&person) && !found.iter().any(|(who, _)| *who == person) {
                found.push((person, origin));
            }
        }
        let allowed = self.let_in(request, found.iter().map(|(person, _)| person.clone()).collect()).await?;
        found.retain(|(person, _)| allowed.contains(person));
        found.sort();
        Ok(found)
    }
}

/// Who has the place in the end, going from one to the next; a circle stops where it closes.
pub(super) fn follow(next: &HashMap<String, String>, person: &str) -> String {
    let mut seen = HashSet::new();
    let mut at = person.to_string();
    while seen.insert(at.clone()) {
        match next.get(&at) {
            Some(to) => at.clone_from(to),
            None => break,
        }
    }
    at
}

/// Whether the place of `from` ends with `to`.
pub(super) fn leads(next: &HashMap<String, String>, from: &str, to: &str) -> bool {
    let mut seen = HashSet::new();
    let mut at = from;
    while at != to {
        match next.get(at) {
            Some(after) if seen.insert(at) => at = after,
            _ => return false,
        }
    }
    true
}

/// Who answers for whom while they are away.
pub(super) async fn away(org: &Db) -> Result<HashMap<String, String>, surrealdb::Error> {
    let mut response = org.query("SELECT VALUE [person, to] FROM approval_away WHERE until > time::now();").await?.check()?;
    let rows: Vec<(String, String)> = response.take(0)?;
    Ok(rows.into_iter().collect())
}

/// Who has an answer that counts, in any step: the people, and the ones they answered for.
pub(super) async fn answered(org: &Db, request: &str) -> Result<Vec<String>, surrealdb::Error> {
    let mut response = org
        .query("SELECT VALUE [person, delegated_from ?? person] FROM approval_answers WHERE request = $request AND void = false;")
        .bind(("request", request.to_string()))
        .await?
        .check()?;
    let rows: Vec<(String, String)> = response.take(0)?;
    Ok(rows.into_iter().flat_map(|(person, origin)| [person, origin]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_followed_to_its_end_and_a_circle_ends() {
        let next = HashMap::from([("mia", "leo"), ("leo", "kim"), ("a", "b"), ("b", "a")].map(|(a, b)| (a.to_string(), b.to_string())));
        assert_eq!(follow(&next, "mia"), "kim");
        assert_eq!(follow(&next, "kim"), "kim");
        assert!(leads(&next, "mia", "kim") && !leads(&next, "kim", "mia"));
        assert!(leads(&next, "a", "b") && !leads(&next, "a", "kim"));
        assert!(["a", "b"].contains(&follow(&next, "a").as_str()));
    }
}
