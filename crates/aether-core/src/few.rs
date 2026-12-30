//! Sorting short lists without paying for it in program size.
//!
//! The sort of the standard library is copied for every type and every order it is used with, 3 to 4 KB each time. That is
//! right for a hundred thousand files and too much for ten printers. Here the sorting itself exists once and works on
//! positions; a new use costs about 200 bytes. The result is the same as with `sort_by`: equal things keep their order.
//!
//! Use `sort_few…` by default. Take the standard library's sort where a list can be really long (file listings, the search
//! index, disk scans) or where the profile shows it.

use std::cmp::Ordering;

pub trait SortFew<T> {
    /// Like `sort_by`.
    fn sort_few_by(&mut self, order: impl FnMut(&T, &T) -> Ordering);

    /// Like `sort_by_key`.
    fn sort_few_by_key<K: Ord>(&mut self, mut key: impl FnMut(&T) -> K) {
        self.sort_few_by(|a, b| key(a).cmp(&key(b)));
    }

    /// Like `sort`.
    fn sort_few(&mut self)
    where
        T: Ord,
    {
        self.sort_few_by(T::cmp);
    }
}

impl<T> SortFew<T> for [T] {
    fn sort_few_by(&mut self, mut order: impl FnMut(&T, &T) -> Ordering) {
        arrange(self.len(), &mut |a, b, what| match what {
            Do::Compare => order(&self[a], &self[b]),
            Do::Swap => {
                self.swap(a, b);
                Ordering::Equal
            }
        });
    }
}

/// What the list is asked for. One function for both, because both need the list.
#[derive(Clone, Copy)]
enum Do {
    Compare,
    Swap,
}

/// Up to this many positions fit on the stack, so sorting them needs no memory. Drawing code sorts lists like these.
const ON_STACK: usize = 64;

#[inline(never)]
fn arrange(n: usize, list: &mut dyn FnMut(usize, usize, Do) -> Ordering) {
    if n < 2 {
        return;
    }
    let mut few = [0u32; ON_STACK];
    let mut many;
    let from: &mut [u32] = if n <= ON_STACK {
        &mut few[..n]
    } else {
        many = vec![0u32; n];
        &mut many
    };
    for (i, p) in from.iter_mut().enumerate() {
        *p = i as u32;
    }
    from.sort_by(|&a, &b| list(a as usize, b as usize, Do::Compare));
    // `from[i]` is the position of what belongs at `i`. Every ring of moves is followed once; a finished place points at
    // itself.
    for start in 0..n {
        let mut at = start;
        loop {
            let next = from[at] as usize;
            from[at] = at as u32;
            if next == start {
                break;
            }
            list(at, next, Do::Swap);
            at = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers that look random but are the same every time.
    fn numbers(n: usize, below: u32) -> Vec<u32> {
        let mut x = 0x9E37_79B9u32;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x % below
            })
            .collect()
    }

    #[test]
    fn same_result_as_the_standard_library() {
        for n in [0, 1, 2, 3, 7, 20, 21, 63, 64, 65, 500] {
            for below in [1, 3, 1000] {
                // The second number tells equal ones apart, so a changed order of equal things would show.
                let list: Vec<(u32, usize)> = numbers(n, below).into_iter().zip(0..).collect();
                let (mut ours, mut std) = (list.clone(), list);
                ours.sort_few_by(|a, b| b.0.cmp(&a.0));
                std.sort_by(|a, b| b.0.cmp(&a.0));
                assert_eq!(ours, std, "{n} below {below}");
            }
        }
    }

    #[test]
    fn keys_and_plain_order() {
        let mut names = vec!["b".to_string(), "C".into(), "a".into(), "B".into()];
        names.sort_few_by_key(|n| n.to_lowercase());
        assert_eq!(names, ["a", "b", "B", "C"]);
        names.sort_few();
        assert_eq!(names, ["B", "C", "a", "b"]);
    }
}
