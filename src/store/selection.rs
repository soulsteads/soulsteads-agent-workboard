//! Issue filters, search ranking and pagination for the SQLite store.
use super::{Error, Result, actionable};
use crate::model::{Issue, IssueFilter, State};
use rusqlite::{Connection, OptionalExtension};

/// A SQL `WHERE` clause over `issues AS i`, with its bound values.
struct Clause {
    sql: String,
    values: Vec<rusqlite::types::Value>,
}
fn variant<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .expect("enum serializes to a string")
}
/// Translates the structured part of a filter to SQL over the generated columns.
/// `None` means the filter contradicts itself and nothing can match.
fn clause(f: &IssueFilter) -> Option<Clause> {
    let mut sql = String::from("1");
    let mut values = vec![];
    let mut and = |text: &str, value: Option<String>| {
        sql.push_str(" AND ");
        sql.push_str(text);
        if let Some(value) = value {
            values.push(rusqlite::types::Value::Text(value));
        }
    };
    // Only a ready issue can be actionable, so that is a filter the index can use.
    let state = match (f.actionable, f.state) {
        (true, Some(s)) if s != State::Ready => return None,
        (true, _) => Some(State::Ready),
        (false, s) => s,
    };
    if f.unassigned && f.assignee.is_some() {
        return None;
    }
    if let Some(v) = &f.project {
        and("i.project=?", Some(v.clone()));
    } else {
        and(
            "i.project NOT GLOB 'private-*' AND NOT EXISTS (SELECT 1 FROM private_projects WHERE project=i.project)",
            None,
        );
    }
    if let Some(v) = f.kind {
        and("i.kind=?", Some(variant(&v)));
    }
    if let Some(v) = state {
        and("i.state=?", Some(variant(&v)));
    }
    if let Some(v) = f.priority {
        and("i.priority=?", Some(variant(&v)));
    }
    if let Some(v) = &f.assignee {
        and("i.assignee=?", Some(v.clone()));
    }
    if f.unassigned {
        and("i.assignee IS NULL", None);
    }
    if let Some(v) = &f.parent {
        and("i.parent=?", Some(v.clone()));
    }
    if let Some(v) = &f.sprint {
        and("i.sprint=?", Some(v.clone()));
    }
    if let Some(v) = &f.label {
        and(
            "i.id IN (SELECT issue FROM issue_labels WHERE label=?)",
            Some(v.clone()),
        );
    }
    Some(Clause { sql, values })
}
/// Board order: priority, then age, then the number in the key; ties keep creation order.
const BOARD_ORDER: &str = "i.prio_rank, i.created, i.seq, i.rowid";
/// Relative weight of each indexed field, in column order: key, title, description,
/// labels, criteria, comments. A match in the title counts most.
const RANKING: &str = "bm25(issue_fts,10.0,10.0,3.0,5.0,2.0,1.0)";

pub(super) struct Hit {
    pub(super) issue: Issue,
    pub(super) score: Option<f64>,
    pub(super) snippet: Option<String>,
}
/// The SQL for a selection, so that it can be run and also have its plan inspected.
pub(super) fn issue_query(
    f: &IssueFilter,
    fts: Option<&str>,
) -> Option<(String, String, Vec<rusqlite::types::Value>)> {
    let Clause {
        sql: filter,
        mut values,
    } = clause(f)?;
    let (from, matching, order, extra) = match fts {
        Some(expression) => {
            values.insert(0, rusqlite::types::Value::Text(expression.to_owned()));
            (
                "issues i JOIN issue_fts ON issue_fts.rowid=i.rowid",
                "issue_fts MATCH ?",
                format!("score DESC, {BOARD_ORDER}"),
                // The internal FTS entry boundary is not display text.
                format!(
                    ", -{RANKING} AS score, replace(replace(replace(
                     snippet(issue_fts,-1,'[',']','…',14),char(31)||char(10),''),
                     char(31)||' ',''),char(31),'') AS snip"
                ),
            )
        }
        None => (
            "issues i",
            "1",
            BOARD_ORDER.to_owned(),
            ", NULL AS score, NULL AS snip".to_owned(),
        ),
    };
    let where_ = format!("{matching} AND {filter}");
    let select = format!("SELECT i.doc{extra} FROM {from} WHERE {where_} ORDER BY {order}");
    let count = format!("SELECT COUNT(*) FROM {from} WHERE {where_}");
    Some((select, count, values))
}
fn hits(tx: &Connection, sql: &str, values: &[rusqlite::types::Value]) -> Result<Vec<Hit>> {
    let mut stmt = tx.prepare_cached(sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(values), |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<f64>>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut found = vec![];
    for row in rows {
        let (doc, score, snippet) = row?;
        found.push(Hit {
            issue: serde_json::from_str(&doc)?,
            score,
            snippet,
        });
    }
    Ok(found)
}
/// Matching issues, best first, and how many match in all.
///
/// Structured fields are resolved by SQL over indexes. Two checks cannot be: the
/// legacy substring `text` filter, and whether blockers and parents allow an issue
/// to be worked on. When either is requested every candidate is loaded to apply
/// them; otherwise only the requested page is read.
pub(super) fn select_issues(
    tx: &Connection,
    f: &IssueFilter,
    fts: Option<&str>,
    page: Option<(usize, usize)>,
) -> Result<(Vec<Hit>, usize)> {
    let Some((select, count, values)) = issue_query(f, fts) else {
        return Ok((vec![], 0));
    };
    let post_filtered = f.text.is_some() || f.actionable;
    if !post_filtered {
        let total: i64 = tx
            .prepare_cached(&count)?
            .query_row(rusqlite::params_from_iter(&values), |r| r.get(0))?;
        let found = match page {
            Some((offset, n)) => hits(tx, &format!("{select} LIMIT {n} OFFSET {offset}"), &values)?,
            None => hits(tx, &select, &values)?,
        };
        return Ok((found, total as usize));
    }
    let needle = f.text.as_deref().map(caseless::default_case_fold_str);
    let mut found = vec![];
    for hit in hits(tx, &select, &values)? {
        if let Some(t) = &needle {
            let i = &hit.issue;
            if !caseless::default_case_fold_str(&format!("{} {} {}", i.key, i.title, i.description))
                .contains(t)
            {
                continue;
            }
        }
        if f.actionable && !actionable(tx, &hit.issue)? {
            continue;
        }
        found.push(hit);
    }
    let total = found.len();
    if let Some((offset, n)) = page {
        found = found.into_iter().skip(offset).take(n).collect();
    }
    Ok((found, total))
}
pub(super) fn filtered(tx: &Connection, f: &IssueFilter) -> Result<Vec<Issue>> {
    Ok(select_issues(tx, f, None, None)?
        .0
        .into_iter()
        .map(|h| h.issue)
        .collect())
}
pub(super) fn saved_query(tx: &Connection, name: &str) -> Result<String> {
    tx.query_row(
        "SELECT query FROM saved_filters WHERE name=?1",
        [name],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("saved filter {name}")))
}
pub(super) fn parse_query(text: &str) -> Result<crate::query::Parsed> {
    crate::query::parse(text).map_err(Error::Invalid)
}
