// Background work: queued jobs with tries and backoff, `every` schedules, and model prunes.

use crate::ast::*;
use crate::interp::{Ctx, Flow, Shared, XR};
use crate::timeutil as tu;
use crate::value::*;
use crate::sqldb::{Db, Dialect, SqlVal};

fn t(s: impl Into<String>) -> SqlVal {
    SqlVal::Text(s.into())
}

fn int_of(v: &SqlVal) -> i64 {
    match v {
        SqlVal::Integer(n) => *n,
        SqlVal::Real(f) => *f as i64,
        SqlVal::Text(s) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

fn text_of(v: &SqlVal) -> String {
    match v {
        SqlVal::Text(s) => s.clone(),
        SqlVal::Integer(n) => n.to_string(),
        _ => String::new(),
    }
}

/// Sets a schedule's last run, adding the row if needed.
fn set_last_run(db: &Db, name: &str, at: i64) {
    let sql = match db.dialect {
        Dialect::Lite => "INSERT OR REPLACE INTO x_schedule (name, last_run) VALUES (?, ?)",
        Dialect::Pg => "INSERT INTO x_schedule (name, last_run) VALUES (?, ?) ON CONFLICT (name) DO UPDATE SET last_run = EXCLUDED.last_run",
        Dialect::My => "REPLACE INTO x_schedule (name, last_run) VALUES (?, ?)",
    };
    db.exec(sql, &[t(name), t(tu::store_time(at))]).ok();
}

fn last_run(db: &Db, name: &str) -> Option<String> {
    match db.scalar("SELECT last_run FROM x_schedule WHERE name = ?", &[t(name)]) {
        Ok(SqlVal::Text(s)) => Some(s),
        _ => None,
    }
}
use serde_json::{Map as JMap, Value as J};
use std::rc::Rc;

pub enum RunResult {
    Done,
    Skipped(String),
    Failed(Rc<ErrVal>),
}

impl<'a> Ctx<'a> {
    fn job(&self, name: &str) -> Option<&'static Job> {
        self.prog.jobs.get(name)
    }

    /// `queue job(args)`: stores the job; in tests outside a request it runs at once.
    pub fn queue(&mut self, e: &'static Expr, env: &Env) -> XR<()> {
        let (name, args, kwargs) = match e {
            Expr::Call(c, a, k, _) => match c.as_ref() {
                Expr::Name(n, _) => (n.as_str(), a.as_slice(), k.as_slice()),
                _ => return Err(self.bug("queue takes a job call like queue grade(s)")),
            },
            Expr::Name(n, _) => (n.as_str(), &[][..], &[][..]),
            _ => return Err(self.bug("queue takes a job call like queue grade(s)")),
        };
        let job = match self.job(name) {
            Some(j) => j,
            None => return Err(self.bug(format!("there is no job '{}'", name))),
        };
        let hints: Vec<Option<u32>> = job.params.iter().map(|p| self.kind_hint(&p.kind)).collect();
        let vals = self.eval_args(args, env, &hints)?;
        let mut kw = Vec::new();
        for (k, x) in kwargs {
            let h = job.params.iter().find(|p| &p.name == k).and_then(|p| self.kind_hint(&p.kind));
            kw.push((k.clone(), self.eval_hint(x, env, h)?));
        }
        let mut o = JMap::new();
        let mut it = vals.into_iter();
        for p in &job.params {
            let v = match it.next() {
                Some(v) => v,
                None => kw.iter().find(|k| k.0 == p.name).map(|k| k.1.clone()).unwrap_or(Value::Null),
            };
            let v = match &v {
                // a file the job will read stays after the request
                Value::File(f) => Value::File(self.hold_file(f, matches!(p.kind, Kind::Scalar(Sc::Image)))?),
                _ => v,
            };
            let j = match &v {
                Value::Row(r) => {
                    let id = r.borrow().vals.get("id").cloned().unwrap_or(Value::Null);
                    self.plain_json(&id)
                }
                _ => self.plain_json(&v),
            };
            o.insert(p.name.clone(), j);
        }
        let now = tu::now_ms();
        self.exec_sql(
            "INSERT INTO x_jobs (name, args, run_at, tries, status, created_at) VALUES (?, ?, ?, 0, 'queued', ?)",
            &[SqlVal::Text(name.to_string()), SqlVal::Text(J::Object(o).to_string()), SqlVal::Text(tu::store_time(now)), SqlVal::Text(tu::store_time(now))],
        )?;
        if self.sh.test && self.req.is_none() {
            run_due(self.sh, self.db, true);
        }
        Ok(())
    }

    fn job_args(&mut self, job: &'static Job, args: &str) -> XR<Option<Env>> {
        let j: J = serde_json::from_str(args).unwrap_or(J::Object(JMap::new()));
        let env = new_env(None, None, true);
        for p in &job.params {
            let raw = j.get(&p.name).cloned().unwrap_or(J::Null);
            let v = match &p.kind {
                Kind::BelongsTo(t) => {
                    let m = match self.model_idx(t) {
                        Some(m) => m,
                        None => return Err(self.bug(format!("no model {}", t))),
                    };
                    let id = crate::out::from_json(&raw);
                    let row = self.find_by_id(m, &id, false)?;
                    if row.is_null() && !p.nullable {
                        return Ok(None);
                    }
                    row
                }
                Kind::Enum(n) => {
                    let s = raw.as_str().unwrap_or("").to_string();
                    self.enum_idx(n).and_then(|e| self.enum_value(e, &s)).unwrap_or(Value::Null)
                }
                Kind::Scalar(Sc::Time) => raw.as_str().and_then(|s| tu::parse_time(s, 0)).map(Value::Time).unwrap_or(Value::Null),
                Kind::Scalar(Sc::Date) => raw.as_str().and_then(tu::parse_date).map(Value::Date).unwrap_or(Value::Null),
                Kind::Scalar(Sc::Dur) => raw.as_i64().map(Value::Dur).unwrap_or(Value::Null),
                Kind::Scalar(Sc::Image) => crate::db::file_from_json(&raw, true),
                Kind::Scalar(Sc::File) => crate::db::file_from_json(&raw, false),
                _ => crate::out::from_json(&raw),
            };
            set_var(&env, &p.name, v);
        }
        Ok(Some(env))
    }

    pub fn run_job(&mut self, job: &'static Job, args: &str) -> RunResult {
        self.file = job.file;
        self.line = job.line;
        let env = match self.job_args(job, args) {
            Ok(Some(e)) => e,
            Ok(None) => return RunResult::Skipped("a row it needs is gone".into()),
            Err(Flow::Err(e)) => return RunResult::Failed(e),
            Err(_) => return RunResult::Done,
        };
        match self.exec_block(&job.body, &env) {
            Ok(_) | Err(Flow::Ret(_)) | Err(Flow::Break) | Err(Flow::Continue) => RunResult::Done,
            Err(Flow::Err(e)) => RunResult::Failed(e),
        }
    }

    fn run_on_fail(&mut self, job: &'static Job, args: &str, e: Rc<ErrVal>) {
        if job.on_fail.is_empty() {
            return;
        }
        let env = match self.job_args(job, args) {
            Ok(Some(env)) => env,
            _ => return,
        };
        set_var(&env, "error", Value::Error(e));
        if let Err(Flow::Err(e2)) = self.exec_block(&job.on_fail, &env) {
            eprintln!("job {} on fail: {} {}", job.name, e2.code, e2.detail);
        }
    }
}

fn backoff_ms(ctx: &mut Ctx, job: &'static Job, tries: i64) -> i64 {
    if job.backoff.is_empty() {
        return 10_000;
    }
    let i = ((tries - 1).max(0) as usize).min(job.backoff.len() - 1);
    let env = new_env(None, None, true);
    match ctx.eval(&job.backoff[i], &env) {
        Ok(Value::Dur(d)) => d,
        Ok(Value::Int(n)) => n * 1000,
        _ => 10_000,
    }
}

/// Runs the jobs that are due. Returns how many ran.
pub fn run_due(sh: &Shared, db: &Db, all: bool) -> usize {
    let mut ran = 0;
    loop {
        let now = tu::now_ms();
        let now_s = tu::store_time(now);
        // jobs whose worker died come back
        db.exec("UPDATE x_jobs SET status = 'queued' WHERE status = 'running' AND locked_until < ?", &[t(&now_s)]).ok();
        let next: Option<(i64, String, String, i64)> = db
            .query("SELECT id, name, args, tries FROM x_jobs WHERE status = 'queued' AND run_at <= ? ORDER BY run_at, id LIMIT 1", &[t(&now_s)])
            .ok()
            .and_then(|r| r.rows.into_iter().next())
            .map(|r| (int_of(&r[0]), text_of(&r[1]), text_of(&r[2]), int_of(&r[3])));
        let (id, name, args, tries) = match next {
            Some(x) => x,
            None => break,
        };
        let job = match sh.prog.jobs.get(&name) {
            Some(j) => j,
            None => {
                db.exec("UPDATE x_jobs SET status = 'failed', last_error = 'no such job' WHERE id = ?", &[SqlVal::Integer(id)]).ok();
                continue;
            }
        };
        let mut ctx = Ctx::new(sh, db);
        let timeout = match &job.timeout {
            Some(e) => match ctx.eval(e, &new_env(None, None, true)) {
                Ok(Value::Dur(d)) => d,
                _ => 600_000,
            },
            None => 600_000,
        };
        let claimed = db
            .exec(
                "UPDATE x_jobs SET status = 'running', tries = tries + 1, locked_until = ? WHERE id = ? AND status = 'queued'",
                &[t(tu::store_time(now + timeout)), SqlVal::Integer(id)],
            )
            .unwrap_or(0);
        if claimed == 0 {
            continue;
        }
        let tries = tries + 1;
        ran += 1;
        let started = tu::now_ms();
        match ctx.run_job(job, &args) {
            RunResult::Done => {
                db.exec("DELETE FROM x_jobs WHERE id = ?", &[SqlVal::Integer(id)]).ok();
                if !sh.test {
                    println!("job {} #{} done in {} ms", name, id, tu::now_ms() - started);
                }
            }
            RunResult::Skipped(why) => {
                db.exec("DELETE FROM x_jobs WHERE id = ?", &[SqlVal::Integer(id)]).ok();
                if !sh.test {
                    println!("job {} #{} skipped: {}", name, id, why);
                }
            }
            RunResult::Failed(e) => {
                let msg = format!("{} {}", e.code, e.detail);
                let max = job.tries.max(1);
                if e.retryable && tries < max && !sh.test {
                    let wait = backoff_ms(&mut ctx, job, tries);
                    db.exec(
                        "UPDATE x_jobs SET status = 'queued', run_at = ?, last_error = ? WHERE id = ?",
                        &[t(tu::store_time(tu::now_ms() + wait)), t(&msg), SqlVal::Integer(id)],
                    )
                    .ok();
                    eprintln!("job {} #{} failed (try {} of {}), again in {} s: {}", name, id, tries, max, wait / 1000, msg);
                } else {
                    db.exec("UPDATE x_jobs SET status = 'failed', last_error = ? WHERE id = ?", &[t(&msg), SqlVal::Integer(id)]).ok();
                    eprintln!("job {} #{} failed: {}", name, id, msg);
                    ctx.run_on_fail(job, &args, e);
                }
            }
        }
        if !all && ran >= 20 {
            break;
        }
    }
    ran
}

fn every_name(e: &Every, i: usize) -> String {
    format!("every:{}:{}", i, e.line)
}

/// When an `every` block is next due, given the last run (UTC ms).
/// The next time an `every` block is due after `last`. Clock times are the app zone's wall-clock times.
fn next_due(spec: &EverySpec, last: i64, zone: &crate::tz::Zone) -> i64 {
    match spec {
        EverySpec::Interval(ms) => {
            let ms = (*ms).max(1000);
            (last.div_euclid(ms) + 1) * ms
        }
        EverySpec::Daily(h, m) => {
            let day = zone.local_date(last);
            let at = |d: i64| zone.to_utc(d * 86_400_000 + (*h as i64) * 3_600_000 + (*m as i64) * 60_000);
            if at(day) > last {
                at(day)
            } else {
                at(day + 1)
            }
        }
        EverySpec::Weekly(wd, h, m) => {
            let mut day = zone.local_date(last);
            loop {
                let t = zone.to_utc(day * 86_400_000 + (*h as i64) * 3_600_000 + (*m as i64) * 60_000);
                if tu::weekday(day) == *wd as i64 && t > last {
                    return t;
                }
                day += 1;
            }
        }
    }
}

/// Runs the `every` blocks that are due, and the prunes once a day.
pub fn run_schedule(sh: &Shared, db: &Db) {
    let now = tu::now_ms();
    let zone = &sh.prog.zone;
    for (i, ev) in sh.prog.everys.iter().enumerate() {
        let name = every_name(ev, i);
        let last = match last_run(db, &name).and_then(|s| tu::parse_time(&s, 0)) {
            Some(t) => t,
            None => {
                set_last_run(db, &name, now);
                continue;
            }
        };
        if next_due(&ev.spec, last, zone) > now {
            continue;
        }
        db.exec("UPDATE x_schedule SET last_run = ? WHERE name = ?", &[t(tu::store_time(now)), t(&name)]).ok();
        let mut ctx = Ctx::new(sh, db);
        ctx.file = ev.file;
        ctx.line = ev.line;
        let env = new_env(None, None, true);
        let started = tu::now_ms();
        match ctx.exec_block(&ev.body, &env) {
            Err(Flow::Err(e)) => eprintln!("every (line {}) failed: {} {}", ev.line, e.code, e.detail),
            _ => println!("every (line {}) done in {} ms", ev.line, tu::now_ms() - started),
        }
    }
    // prunes: once a day
    let has_prunes = sh.prog.models.iter().any(|m| !m.prunes.is_empty());
    if has_prunes {
        let due = match last_run(db, "prune").and_then(|s| tu::parse_time(&s, 0)) {
            Some(t) => now - t >= 86_400_000,
            None => true,
        };
        if due {
            set_last_run(db, "prune", now);
            let n = prune(sh, db);
            if n > 0 {
                println!("prune: {} rows deleted", n);
            }
        }
    }
}

pub fn prune(sh: &Shared, db: &Db) -> i64 {
    let mut total = 0;
    for (mi, m) in sh.prog.models.iter().enumerate() {
        for p in &m.prunes {
            let mut ctx = Ctx::new(sh, db);
            ctx.file = m.file;
            ctx.line = m.line;
            let env = new_env(None, None, true);
            let q = Query::all(mi as u32);
            let r = (|| -> XR<i64> {
                let mut q = q;
                if let Some(c) = ctx.where_sql(&q, p, &env)? {
                    q.conds.push(c);
                } else {
                    return Ok(0);
                }
                let rows = ctx.query_rows(&q)?;
                let mut n = 0;
                for r in rows {
                    if ctx.delete_row(&r)? {
                        n += 1;
                    }
                }
                Ok(n)
            })();
            match r {
                Ok(n) => total += n,
                Err(Flow::Err(e)) => eprintln!("prune {}: {} {}", m.name, e.code, e.detail),
                Err(_) => {}
            }
        }
    }
    total
}
