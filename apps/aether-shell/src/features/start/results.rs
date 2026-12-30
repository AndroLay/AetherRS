//! What is typed becomes results: programs, settings, files, sums and commands.

use aether_shell_rt::bar::MAXAPPS;
use aether_shell_rt::prelude::*;
use aether_shell_rt::programs::APPS;
use crate::query::{
    W12Q_CALC, W12Q_CMD, W12Q_FILES, W12Q_NORMAL, w12_calc_eval, w12_calc_format, w12_calc_looks_like,
    w12_query_classify,
};
use crate::search::{
    W12SearchFields, W12SearchHit, W12SearchQuery, w12_search_build_fields, w12_search_make_query, w12_search_score,
    w12_search_top_add, w12_search_top_sort,
};
use super::commands::{PALETTE_CMDS, is_command};
use super::file_search::{FS_RES, FsResult, fs_query};
use super::settings_pages::{ST_SETTINGS, st_settings_ensure};
use super::state::{FS_GEN, FS_RUNNING, START, ST_HITS_Q, ST_Q_LEN};
use super::usage::used_boost;

/// What was typed and what was found.
pub(super) struct ResultState {
    pub(super) query: RefCell<[u16; 64]>,
    pub(super) hits: RefCell<Vec<StHit>>,
    pub(super) count: Cell<i32>,
    pub(super) selected: Cell<i32>,
    pub(super) round: Cell<i32>,
    pub(super) sum: RefCell<String>,
}

impl ResultState {
    pub(super) const fn new() -> Self {
        Self {
            query: RefCell::new([0u16; 64]),
            hits: RefCell::new(Vec::new()),
            count: Cell::new(0),
            selected: Cell::new(0),
            round: Cell::new(-1),
            sum: RefCell::new(String::new()),
        }
    }
}

pub(super) const START_MAXQ: i32 = 63;
pub(super) const START_HITS: i32 = 24;
// Kinds of results, kept in `StHit.kind`.
pub(super) const ST_HIT_APP_INDEX: i32 = 0;
pub(super) const ST_HIT_APP_LIST: i32 = 1;
pub(super) const ST_HIT_SETTING: i32 = 2;
pub(super) const ST_HIT_FILE: i32 = 3;
pub(super) const ST_HIT_CALC: i32 = 4;
pub(super) const ST_HIT_CMD: i32 = 5;

/// One search result.
pub(super) type StHit = W12SearchHit;

/// A program's search fields. `snapshot` keeps the name they were made from; when it changes, they are made again.
#[derive(Default)]
struct StAppSearchFields {
    pub used: bool,
    pub snapshot: String,
    pub fields: Option<W12SearchFields>,
}

static ST_HITS_FS_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static ST_CMD_TEXT: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static ST_FS_SENT_Q: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));
static ST_FS_SENT_CAP: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static ST_FS_SENT_GEN: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
static ST_APP_SEARCH: SyncCell<RefCell<Vec<StAppSearchFields>>> = SyncCell::new(RefCell::new(Vec::new()));

/// Makes the programs' search fields again when a name changed. The names are copied, so that `APPS` isn't borrowed
/// meanwhile.
fn st_app_search_ensure() {
    let count = crate::features::dock::parts::apps_count().clamp(0, MAXAPPS) as usize;
    let names: Vec<String> = APPS.borrow().iter().take(count).map(|a| a.name.clone()).collect();
    let slots = MAXAPPS as usize;
    let mut sf = ST_APP_SEARCH.borrow_mut();
    if sf.len() < slots {
        sf.resize_with(slots, StAppSearchFields::default);
    }
    for (i, slot) in sf.iter_mut().enumerate().take(slots) {
        match names.get(i) {
            Some(name) => {
                if slot.used && slot.snapshot == *name && slot.fields.is_some() {
                    continue;
                }
                slot.used = true;
                slot.snapshot = name.clone();
                slot.fields = w12_search_build_fields(name);
            }
            None => {
                *slot = StAppSearchFields::default();
            }
        }
    }
}

/// The last file results, or None when there are none yet.
pub(super) fn st_fs_result() -> Option<&'static FsResult> {
    let p = FS_RES.get();
    if p.is_null() {
        None
    } else {
        // SAFETY: filesearch owns the pointer; it is only read briefly on the UI thread and the result is copied.
        Some(unsafe { &*p })
    }
}

/// Copies a UTF-16 string up to its NUL (or all of the buffer) into a String.
pub(super) fn st_wide_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Adds a result to the best START_HITS.
fn st_add_hit(hit: StHit) {
    let mut hits = START.found.hits.borrow_mut();
    if hits.len() != START_HITS as usize {
        hits.resize(START_HITS as usize, StHit::default());
    }
    let mut n = START.found.count.get();
    w12_search_top_add(&mut hits[..], Some(&mut n), Some(&hit));
    START.found.count.set(n);
}

/// The name shown for a result. Out of range → empty.
pub(super) fn st_hit_name(h: &StHit) -> String {
    match h.kind {
        ST_HIT_APP_INDEX => START.index
            .borrow()
            .get(h.reference as usize)
            .map(|e| e.name.clone())
            .unwrap_or_default(),
        ST_HIT_SETTING => ST_SETTINGS
            .get(h.reference as usize)
            .map(|st| st.name.to_string())
            .unwrap_or_default(),
        ST_HIT_FILE => st_fs_result()
            .filter(|r| h.reference >= 0 && h.reference < r.n)
            .map(|r| st_wide_to_string(&r.name[h.reference as usize]))
            .unwrap_or_default(),
        ST_HIT_CALC => START.found.sum.borrow().clone(),
        ST_HIT_CMD => {
            if h.reference > 0 {
                PALETTE_CMDS
                    .get((h.reference - 1) as usize)
                    .map(|c| c.label.to_string())
                    .unwrap_or_default()
            } else {
                ST_CMD_TEXT.borrow().clone()
            }
        }
        _ => APPS
            .borrow()
            .get(h.reference as usize)
            .map(|a| a.name.clone())
            .unwrap_or_default(),
    }
}

/// Makes one result.
fn st_make_hit(kind: i32, reference: i32, score: i32, match_pos: i32, match_len: i32, order: i32) -> StHit {
    StHit {
        kind,
        reference,
        score,
        match_pos,
        match_len,
        order,
    }
}

/// The current query, from its UTF-16 buffer and length.
pub(super) fn st_query_string() -> String {
    let q = START.found.query.borrow();
    let n = (ST_Q_LEN.get().clamp(0, START_MAXQ) as usize).min(q.len());
    String::from_utf16_lossy(&q[..n])
}

/// Takes at most `max_units` UTF-16 units of a text.
pub(super) fn st_clip_units(text: &str, max_units: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(max_units).collect();
    String::from_utf16_lossy(&units)
}

/// True when one of the best results (k < nHits) has this name already, case ignored.
fn st_has_hit_named(name: &str) -> bool {
    let n = START.found.count.get().clamp(0, START_HITS) as usize;
    let want = name.to_lowercase();
    let hits = START.found.hits.borrow();
    (0..n).any(|k| {
        hits.get(k)
            .is_some_and(|h| st_hit_name(h).to_lowercase() == want)
    })
}

/// Works out the results of the current query. Called when the query, the index or the files change.
pub fn st_search() {
    let query = st_query_string();
    if query.is_empty() {
        // An empty query: clear the results and the key of the last file query.
        START.found.count.set(0);
        ST_HITS_Q.borrow_mut().clear();
        ST_FS_SENT_Q.borrow_mut().clear();
        ST_FS_SENT_CAP.set(0);
        ST_FS_SENT_GEN.set(-1);
        return;
    }
    // Nothing changed since the last search: skip it.
    if START.found.round.get() == START.index_round.get()
        && ST_HITS_FS_GEN.get() == FS_GEN.get()
        && *ST_HITS_Q.borrow() == query
    {
        return;
    }
    *ST_HITS_Q.borrow_mut() = st_clip_units(&query, START_MAXQ as usize);
    START.found.round.set(START.index_round.get());
    st_settings_ensure();

    let mut rest: &str = &query;
    let mode = w12_query_classify(&query, Some(&mut rest));
    let normal = mode == W12Q_NORMAL;
    START.found.count.set(0);
    let napps = crate::features::dock::parts::apps_count();
    let n_idx = START.index.borrow().len() as i32;

    // Programs and settings only in NORMAL mode.
    let mut named = false;
    if normal {
        let mut wq = W12SearchQuery::default();
        w12_search_make_query(&query, &mut wq);
        let mut app_hits = 0;
        {
            let idx = START.index.borrow();
            for (i, e) in idx.iter().enumerate() {
                let mut mp = -1i32;
                let mut ml = 0i32;
                let sc = w12_search_score(
                    &e.fields.lower,
                    &e.fields.initials,
                    Some(&wq),
                    Some(&mut mp),
                    Some(&mut ml),
                );
                if sc != 0 {
                    app_hits += 1;
                    let sc = if sc < 1000 { sc + used_boost(&e.name) } else { sc };
                    st_add_hit(st_make_hit(ST_HIT_APP_INDEX, i as i32, sc, mp, ml, i as i32));
                }
            }
        }
        // Dock programs that aren't in the index (duplicates are checked against the best results so far).
        st_app_search_ensure();
        for i in 0..napps.clamp(0, MAXAPPS) as usize {
            let (sc, mp, ml) = {
                let sf = ST_APP_SEARCH.borrow();
                let Some(f) = sf.get(i).and_then(|x| x.fields.as_ref()) else {
                    continue;
                };
                let mut mp = -1i32;
                let mut ml = 0i32;
                let sc = w12_search_score(&f.lower, &f.initials, Some(&wq), Some(&mut mp), Some(&mut ml));
                (sc, mp, ml)
            };
            if sc == 0 {
                continue;
            }
            let name = APPS
                .borrow()
                .get(i)
                .map(|a| a.name.clone())
                .unwrap_or_default();
            if st_has_hit_named(&name) {
                continue;
            }
            st_add_hit(st_make_hit(ST_HIT_APP_LIST, i as i32, sc, mp, ml, n_idx + i as i32));
        }
        named = app_hits > 0;
        // Nothing fits as typed: forgive a slip.
        if app_hits == 0 {
            for (i, e) in START.index.borrow().iter().enumerate() {
                let sc = crate::search::w12_search_fuzzy(&e.fields.lower, &wq);
                if sc != 0 {
                    st_add_hit(st_make_hit(ST_HIT_APP_INDEX, i as i32, sc + used_boost(&e.name) / 3, -1, 0, i as i32));
                }
            }
        }
        // Settings & Windows command aliases: exact match first, with boost for direct Windows command names/acronyms,
        // plus fuzzy typo fallback when nothing matched strictly.
        {
            let q_trim = query.trim().to_ascii_lowercase();
            let sfs = START.settings.borrow();
            let mut setting_hits = 0usize;
            for (i, f) in sfs.iter().enumerate() {
                let Some(st) = ST_SETTINGS.get(i) else { continue };
                // Explicit "AetherRS ..." entries only appear in Side-by-side mode (no duplicates in AetherRS-only, hidden when Off).
                if st.name.starts_with("AetherRS ")
                    && st.uri.ends_with(".exe")
                    && !crate::apps::show_side_by_side_entry(st.uri)
                {
                    continue;
                }
                if st.uri == "aethersearch.exe" && !crate::apps::enabled(&crate::apps::SEARCH) {
                    continue;
                }
                let exact_cmd = st.uri.eq_ignore_ascii_case(&q_trim)
                    || st.uri.strip_suffix(".exe").is_some_and(|u| u.eq_ignore_ascii_case(&q_trim))
                    || st.uri.strip_suffix(".msc").is_some_and(|u| u.eq_ignore_ascii_case(&q_trim))
                    || st.keywords.split_whitespace().any(|kw| kw.eq_ignore_ascii_case(&q_trim));
                if !exact_cmd
                    && !st.uri.starts_with("ms-settings:")
                    && !st.name.starts_with("AetherRS ")
                    && st.uri != "aethersearch.exe"
                    && st_has_hit_named(st.name)
                {
                    continue;
                }
                let sc = w12_search_score(&f.lower, &f.initials, Some(&wq), None, None);
                if sc != 0 {
                    setting_hits += 1;
                    let boosted = if exact_cmd { sc.max(900) + 350 } else { sc };
                    st_add_hit(st_make_hit(
                        ST_HIT_SETTING,
                        i as i32,
                        boosted,
                        -1,
                        wq.length,
                        n_idx + napps + i as i32,
                    ));
                }
            }
            if setting_hits == 0 {
                for (i, f) in sfs.iter().enumerate() {
                    let Some(st) = ST_SETTINGS.get(i) else { continue };
                    if st.name.starts_with("AetherRS ")
                        && st.uri.ends_with(".exe")
                        && !crate::apps::show_side_by_side_entry(st.uri)
                    {
                        continue;
                    }
                    if st.uri == "aethersearch.exe" && !crate::apps::enabled(&crate::apps::SEARCH) {
                        continue;
                    }
                    let sc = crate::search::w12_search_fuzzy(&f.lower, &wq);
                    if sc != 0 {
                        st_add_hit(st_make_hit(
                            ST_HIT_SETTING,
                            i as i32,
                            sc,
                            -1,
                            wq.length,
                            n_idx + napps + i as i32,
                        ));
                    }
                }
            }
        }
    }

    // Calculator & Smart Unit Converter (`71-20`): only with a valid result.
    let mut calc_hit = false;
    if mode == W12Q_CALC || (normal && w12_calc_looks_like(rest)) {
        let mut v = 0.0f64;
        if w12_calc_eval(rest, &mut v) {
            let mut buf = [0u16; 64];
            w12_calc_format(v, &mut buf);
            let num = st_wide_to_string(&buf);
            *START.found.sum.borrow_mut() = st_clip_units(&format!("= {num}"), 63);
            st_add_hit(st_make_hit(ST_HIT_CALC, 0, 1100, -1, 0, -1));
            calc_hit = true;
        }
    }
    if !calc_hit && (mode == W12Q_CALC || normal) {
        if let Some(conv) = crate::query::w12_spotlight_answer(rest) {
            *START.found.sum.borrow_mut() = st_clip_units(&conv, 63);
            st_add_hit(st_make_hit(ST_HIT_CALC, 0, 1120, -1, 0, -1));
        }
    }

    // Command Palette (`>`): match built-in actions first, and still allow running arbitrary commands.
    if mode == W12Q_CMD {
        let needle = rest.trim().to_ascii_lowercase();
        let mut shown = 0usize;
        for (i, cmd) in PALETTE_CMDS.iter().enumerate() {
            let label_low = cmd.label.to_ascii_lowercase();
            let hit = needle.is_empty()
                || needle
                    .split_whitespace()
                    .all(|tok| label_low.contains(tok) || cmd.keywords.contains(tok));
            if hit {
                let score = if needle.is_empty() { 1150 - i as i32 } else { 1200 - i as i32 };
                st_add_hit(st_make_hit(ST_HIT_CMD, (i + 1) as i32, score, -1, 0, i as i32));
                shown += 1;
                if shown >= 8 {
                    break;
                }
            }
        }
    }
    if (mode == W12Q_CMD && !rest.is_empty()) || (normal && !named && is_command(rest)) {
        *ST_CMD_TEXT.borrow_mut() = st_clip_units(&format!("Run: {rest}"), 95);
        st_add_hit(st_make_hit(ST_HIT_CMD, 0, 1050, -1, 0, -1));
    }

    // Files: only ask again when the query's key changed.
    if mode == W12Q_NORMAL || mode == W12Q_FILES {
        let cap: i32 = if mode == W12Q_FILES { 20 } else { 8 };
        if rest.is_empty() {
            ST_FS_SENT_Q.borrow_mut().clear();
            ST_FS_SENT_CAP.set(0);
            ST_FS_SENT_GEN.set(-1);
        } else if !FS_RUNNING.get()
            || ST_FS_SENT_GEN.get() != FS_GEN.get()
            || ST_FS_SENT_CAP.get() != cap
            || ST_FS_SENT_Q.borrow().as_str() != rest
        {
            fs_query(rest, cap);
            if FS_RUNNING.get() {
                *ST_FS_SENT_Q.borrow_mut() = st_clip_units(rest, START_MAXQ as usize);
                ST_FS_SENT_CAP.set(cap);
                ST_FS_SENT_GEN.set(FS_GEN.get());
            }
        }
        // File results only count when they belong to this query's generation.
        if !rest.is_empty() {
            if let Some(fs) = st_fs_result() {
                if fs.r#gen == FS_GEN.get() {
                    for i in 0..fs.n.clamp(0, 20) {
                        let h = fs.hit[i as usize];
                        st_add_hit(st_make_hit(
                            ST_HIT_FILE,
                            i,
                            h.score,
                            h.match_pos,
                            h.match_len,
                            100000 + i,
                        ));
                    }
                }
            }
        }
    }

    {
        let n = START.found.count.get().clamp(0, START_HITS) as usize;
        if n > 0 {
            let mut hits = START.found.hits.borrow_mut();
            w12_search_top_sort(&mut hits[..n]);
        }
    }
    ST_HITS_FS_GEN.set(FS_GEN.get());
    if START.found.selected.get() > START.found.count.get() {
        START.found.selected.set(START.found.count.get());
    }
}
