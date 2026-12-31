//! Plain functions for Start's lists, without Win32.

/// What `w12_start_build_pin_indices` needs to know about a program.
pub trait AppLike {
    /// Its place among Start's pinned programs; 0 = not pinned to Start.
    fn spin(&self) -> i32;
    /// -1 not pinned, 0 left group, 1 right group.
    fn pin(&self) -> i32;
}

/// Fills `out` with indices into `apps` and gives their number. `count` and `limit` are limited by the lengths of
/// `apps` and `out`.
pub fn w12_start_build_pin_indices<A: AppLike>(
    apps: &[A],
    count: i32,
    limit: i32,
    out: &mut [i32],
) -> i32 {
    let limit = limit.min(out.len().min(i32::MAX as usize) as i32);
    let count = count.min(apps.len().min(i32::MAX as usize) as i32);
    if count <= 0 || limit <= 0 {
        return 0;
    }

    let mut selected: i32 = 0;
    let mut has_start_order = false;
    for i in 0..count {
        let spin = apps[i as usize].spin();
        if spin <= 0 {
            continue;
        }
        has_start_order = true;

        let mut pos: i32 = 0;
        while pos < selected && apps[out[pos as usize] as usize].spin() <= spin {
            pos += 1;
        }
        if pos >= limit {
            continue;
        }

        let new_count = if selected < limit { selected + 1 } else { limit };
        for j in ((pos + 1)..new_count).rev() {
            out[j as usize] = out[(j - 1) as usize];
        }
        out[pos as usize] = i;
        selected = new_count;
    }
    if has_start_order {
        return selected;
    }

    for side in 0..2 {
        for i in 0..count {
            if selected >= limit {
                break;
            }
            if apps[i as usize].pin() == side {
                out[selected as usize] = i;
                selected += 1;
            }
        }
    }
    selected
}
