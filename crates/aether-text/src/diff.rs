//! Line diff with Myers' algorithm (O(ND)), without dependencies. `edits` gives the Eq/Del/Add steps, `side_by_side`
//! turns them into rows for two columns.
#![allow(dead_code)]

/// Most differences (D). Above this the texts are too different and the diff is given up.
pub const MAX_D: usize = 1500;

/// One step of the diff. Eq = (index in a, index in b); Del = index in a; Add = index in b.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Eq(usize, usize),
    Del(usize),
    Add(usize),
}

/// The kind of a row in the side-by-side view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Same,
    /// Only on the left (a).
    Del,
    /// Only on the right (b).
    Add,
    /// Changed: on both sides, with different text.
    Mod,
}

/// One side-by-side row. `l` and `r` are line indices in a and b (None = empty).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub l: Option<usize>,
    pub r: Option<usize>,
    pub kind: Kind,
}

/// Myers' diff. `None` when there are more than `MAX_D` differences.
pub fn edits<S: AsRef<str>>(a: &[S], b: &[S]) -> Option<Vec<Edit>> {
    let n = a.len() as i64;
    let m = b.len() as i64;
    let lim = ((n + m).max(0) as usize).min(MAX_D);
    let off = lim as i64 + 1;
    let mut v = vec![0i32; 2 * lim + 3];
    // trace[d] = copy of v at the start of step d (the state after step d-1), range -d..=d.
    let mut trace: Vec<Vec<i32>> = Vec::new();
    let mut found = false;

    'outer: for d in 0..=lim {
        let di = d as i64;
        trace.push(v[(off - di) as usize..=(off + di) as usize].to_vec());
        let mut k = -di;
        while k <= di {
            let idx = |j: i64| (off + j) as usize;
            let mut x: i64 = if k == -di || (k != di && (v[idx(k - 1)] as i64) < v[idx(k + 1)] as i64) {
                v[idx(k + 1)] as i64
            } else {
                v[idx(k - 1)] as i64 + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize].as_ref() == b[y as usize].as_ref() {
                x += 1;
                y += 1;
            }
            v[idx(k)] = x as i32;
            if x >= n && y >= m {
                found = true;
                break 'outer;
            }
            k += 2;
        }
    }
    if !found {
        return None;
    }

    let mut out = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (0..trace.len()).rev() {
        let di = d as i64;
        let t = &trace[d];
        let get = |j: i64| t[(j + di) as usize] as i64;
        if d == 0 {
            while x > 0 && y > 0 {
                out.push(Edit::Eq((x - 1) as usize, (y - 1) as usize));
                x -= 1;
                y -= 1;
            }
            break;
        }
        let k = x - y;
        let prev_k = if k == -di || (k != di && get(k - 1) < get(k + 1)) { k + 1 } else { k - 1 };
        let prev_x = get(prev_k);
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            out.push(Edit::Eq((x - 1) as usize, (y - 1) as usize));
            x -= 1;
            y -= 1;
        }
        if x == prev_x {
            out.push(Edit::Add((y - 1) as usize));
        } else {
            out.push(Edit::Del((x - 1) as usize));
        }
        x = prev_x;
        y = prev_y;
    }
    out.reverse();
    Some(out)
}

/// Turns the diff into side-by-side rows. Del and Add blocks next to each other are paired as Mod.
pub fn side_by_side<S: AsRef<str>>(a: &[S], b: &[S]) -> Option<Vec<Row>> {
    let ed = edits(a, b)?;
    let mut out = Vec::new();
    let mut dels: Vec<usize> = Vec::new();
    let mut adds: Vec<usize> = Vec::new();
    for e in ed {
        match e {
            Edit::Del(x) => dels.push(x),
            Edit::Add(y) => adds.push(y),
            Edit::Eq(x, y) => {
                flush(&mut out, &mut dels, &mut adds);
                out.push(Row { l: Some(x), r: Some(y), kind: Kind::Same });
            }
        }
    }
    flush(&mut out, &mut dels, &mut adds);
    Some(out)
}

fn flush(out: &mut Vec<Row>, dels: &mut Vec<usize>, adds: &mut Vec<usize>) {
    let n = dels.len().max(adds.len());
    for i in 0..n {
        let l = dels.get(i).copied();
        let r = adds.get(i).copied();
        let kind = match (l, r) {
            (Some(_), Some(_)) => Kind::Mod,
            (Some(_), None) => Kind::Del,
            _ => Kind::Add,
        };
        out.push(Row { l, r, kind });
    }
    dels.clear();
    adds.clear();
}
