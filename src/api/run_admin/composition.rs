use super::{database_error, records::array, AdminError, State};
use crate::infra::database::Runs;
use axum::{
    extract::{Path, Query, State as Extract},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const MAX_RUNS: usize = 200;
const TALLY_KEYS: [&str; 9] = [
    "input",
    "output",
    "reasoning",
    "calls",
    "measured",
    "failed",
    "estimatedInput",
    "estimatedOutput",
    "ms",
];

#[derive(Deserialize)]
pub(super) struct Report {
    a: String,
    b: Option<String>,
}

pub(super) async fn report(
    Extract(state): Extract<State>,
    Path(project): Path<String>,
    Query(query): Query<Report>,
) -> Result<Json<Value>, AdminError> {
    let invalid = || {
        AdminError::bad(format!(
            "a (required) and b are run ids such as 350-354,360 (at most {MAX_RUNS})"
        ))
    };
    let a = ids(&query.a).ok_or_else(invalid)?;
    let b = query
        .b
        .as_deref()
        .filter(|text| !text.trim().is_empty())
        .map(|text| ids(text).ok_or_else(invalid))
        .transpose()?;
    let ids = a
        .iter()
        .chain(b.iter().flatten())
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let db = state
        .db
        .pool(&project)?
        .get()
        .await
        .map_err(database_error)?;
    let legacy = if Runs(&state.db).has_archive(&project) {
        "UNION ALL SELECT id::bigint,query,status,settings#>>'{plan,mode}',duration_ms,usage,budget
            FROM augment_runs WHERE id=ANY($1::bigint[]) AND NOT EXISTS (SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=augment_runs.id)"
    } else {
        ""
    };
    let sql = format!("SELECT to_jsonb(rows) FROM (
        SELECT a.number AS id, r.request->>'query' AS query,
          CASE WHEN failure IS NOT NULL OR snapshot#>>'{{termination,result,context_error}}' IS NOT NULL THEN 'error'
               WHEN snapshot->>'termination' IS NOT NULL THEN 'ok' ELSE 'running' END AS status,
          coalesce(snapshot#>>'{{termination,result,plan,mode}}','classic') AS mode,
          (extract(epoch FROM a.finished_at-r.created_at)*1000)::bigint AS duration,
          snapshot#>'{{termination,result,usage}}' AS usage,snapshot#>'{{termination,result,budget}}' AS budget
          FROM dc_admin_runs a JOIN dc_runs r ON r.id=a.run_id WHERE a.number=ANY($1::bigint[])
          AND NOT EXISTS (SELECT 1 FROM dc_admin_deleted_runs d WHERE d.number=a.number)
        {legacy}) rows ORDER BY id");
    let rows = db
        .query(&sql, &[&ids])
        .await
        .map_err(database_error)?
        .into_iter()
        .map(|row| row.get::<_, Value>(0))
        .collect::<Vec<_>>();
    Ok(Json(
        json!({"a":side(&a,&rows), "b":b.map(|ids|side(&ids,&rows))}),
    ))
}

fn ids(text: &str) -> Option<Vec<i64>> {
    let mut ids = BTreeSet::new();
    let parse = |part: &str| {
        let part = part.trim();
        let part = part.strip_prefix('#').unwrap_or(part);
        if part.is_empty() || part.len() > 9 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse::<i64>().ok().filter(|n| *n > 0)
    };
    for part in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (from, to) = match part.split_once('-') {
            Some((from, to)) => (parse(from)?, parse(to)?),
            None => {
                let from = parse(part)?;
                (from, from)
            }
        };
        if to < from || to - from >= MAX_RUNS as i64 {
            return None;
        }
        ids.extend(from..=to);
        if ids.len() > MAX_RUNS {
            return None;
        }
    }
    (!ids.is_empty()).then(|| ids.into_iter().collect())
}

#[derive(Clone, Copy, Default)]
struct Tally([u64; 9]);

impl Tally {
    fn add(&mut self, item: &Value) {
        for (key, current) in TALLY_KEYS.iter().zip(&mut self.0) {
            *current += number(&item[*key]);
        }
    }

    fn total(&self) -> u64 {
        self.0[0] + self.0[1]
    }

    fn json(&self) -> Value {
        Value::Object(
            TALLY_KEYS
                .iter()
                .zip(self.0)
                .map(|(key, n)| ((*key).into(), json!(n)))
                .collect(),
        )
    }
}

fn number(value: &Value) -> u64 {
    value.as_u64().unwrap_or(0)
}

#[derive(Default)]
struct RouterShare {
    tally: Tally,
    judged: usize,
    candidates: u64,
    selected: u64,
    empty: usize,
}

#[derive(Default)]
struct Composition {
    chat: [Tally; 3],
    embedding: [Tally; 3],
    stages: BTreeMap<String, Tally>,
    nodes: BTreeMap<String, Tally>,
    cells: BTreeMap<(String, String), Tally>,
    routers: BTreeMap<String, RouterShare>,
    materials: BTreeMap<String, [u64; 3]>,
    fits: BTreeMap<String, [u64; 3]>,
    context_tokens: u64,
}

impl Composition {
    fn add(&mut self, row: &Value) -> u64 {
        let usage = &row["usage"];
        let mut generation = Tally::default();
        self.context_tokens += number(&usage["context"]["tokens"]);
        for entry in array(&usage["entries"]) {
            let node = entry["node"].as_str().unwrap_or_default();
            let stage = entry["stage"].as_str().unwrap_or_default();
            let scope = if stage == "run-search" {
                2
            } else if matches!(node, "answer:before" | "answer:after") {
                1
            } else {
                0
            };
            if entry["kind"] != "chat" {
                self.embedding[scope].add(entry);
                continue;
            }
            self.chat[scope].add(entry);
            if scope != 0 {
                continue;
            }
            generation.add(entry);
            let node = node.split(':').next().unwrap_or_default();
            self.stages.entry(stage.into()).or_default().add(entry);
            self.nodes.entry(node.into()).or_default().add(entry);
            self.cells
                .entry((node.into(), stage.into()))
                .or_default()
                .add(entry);
            if let Some(router) = entry["router"].as_str() {
                self.routers
                    .entry(router.into())
                    .or_default()
                    .tally
                    .add(entry);
            }
        }
        for route in array(&usage["routes"]) {
            if let Some(router) = route["router"].as_str() {
                let found = self.routers.entry(router.into()).or_default();
                found.judged += 1;
                found.candidates += number(&route["candidates"]);
                let selected = number(&route["selected"]);
                found.selected += selected;
                found.empty += usize::from(selected == 0);
            }
        }
        for material in array(&usage["materials"]) {
            if let Some(researcher) = material["researcher"].as_str() {
                let found = self.materials.entry(researcher.into()).or_default();
                found[0] += 1;
                found[1] += number(&material["count"]);
                found[2] += number(&material["tokens"]);
            }
        }
        for fit in array(&row["budget"]["fits"]) {
            if let Some(kind) = fit["kind"].as_str() {
                let found = self.fits.entry(kind.into()).or_default();
                found[0] += 1;
                found[1] += number(&fit["before"]);
                found[2] += number(&fit["after"]);
            }
        }
        generation.total()
    }

    fn output(self, runs: usize) -> Value {
        let whole = self.chat[0].total();
        let share = |key: &str, part: Tally| {
            let mut row = part.json();
            row["key"] = json!(key);
            row["share"] = json!(if whole == 0 {
                0.0
            } else {
                part.total() as f64 / whole as f64
            });
            row
        };
        let ranked = |rows: BTreeMap<String, Tally>| {
            let mut rows = rows.into_iter().collect::<Vec<_>>();
            rows.sort_by_key(|(_, t)| std::cmp::Reverse(t.total()));
            rows.into_iter()
                .map(|(key, t)| share(&key, t))
                .collect::<Vec<_>>()
        };
        let mut cells = self.cells.into_iter().collect::<Vec<_>>();
        cells.sort_by_key(|(_, t)| std::cmp::Reverse(t.total()));
        let cells = cells
            .into_iter()
            .map(|((node, stage), part)| {
                let mut row = share(&json!([node, stage]).to_string(), part);
                row["node"] = json!(node);
                row["stage"] = json!(stage);
                row
            })
            .collect::<Vec<_>>();
        let mut routers = self.routers.into_iter().collect::<Vec<_>>();
        routers.sort_by_key(|(_, r)| std::cmp::Reverse(r.tally.total()));
        let routers = routers
            .into_iter()
            .map(|(key, router)| {
                let mut row = share(&key, router.tally);
                row["judged"] = json!(router.judged);
                row["candidates"] = json!(router.candidates);
                row["selected"] = json!(router.selected);
                row["empty"] = json!(router.empty);
                row
            })
            .collect::<Vec<_>>();
        let mut materials = self.materials.into_iter().collect::<Vec<_>>();
        materials.sort_by_key(|(_, r)| std::cmp::Reverse(r[2]));
        let materials=materials.into_iter().map(|(key,[nodes,count,tokens])|json!({"key":key,"nodes":nodes,"count":count,"tokens":tokens})).collect::<Vec<_>>();
        let fits=self.fits.into_iter().map(|(key,[count,before,after])|json!({"key":key,"count":count,"before":before,"after":after})).collect::<Vec<_>>();
        let scopes = |[generation, compare, record]: [Tally; 3]| json!({"generation":generation.json(),"compare":compare.json(),"record":record.json()});
        json!({"runs":runs,"chat":scopes(self.chat),"embedding":scopes(self.embedding),"stages":ranked(self.stages),
            "nodes":ranked(self.nodes),"cells":cells,"routers":routers,"materials":materials,"fits":fits,"contextTokens":self.context_tokens})
    }
}

fn side(ids: &[i64], rows: &[Value]) -> Value {
    let mut aggregate = Composition::default();
    let mut chosen = BTreeSet::new();
    let runs=rows.iter().filter_map(|row| {
        let id=row["id"].as_i64()?;
        if !ids.contains(&id) || row["usage"].is_null() { return None; }
        chosen.insert(id);
        let total=aggregate.add(row);
        Some(json!({"id":id,"query":row["query"],"status":row["status"],"mode":row["mode"].as_str().unwrap_or("classic"),
            "size":row["budget"]["size"],"durationMs":row["duration"],"total":total,"context":row["usage"]["context"]["tokens"]}))
    }).collect::<Vec<_>>();
    let missing = ids
        .iter()
        .filter(|id| !chosen.contains(id))
        .collect::<Vec<_>>();
    json!({"composition":aggregate.output(runs.len()),"runs":runs,"missing":missing})
}
