//! A line-by-line comparison of two scripts (Myers' algorithm).

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Line<'a> {
    Same(&'a str),
    Removed(&'a str),
    Added(&'a str),
}

/// Past this many differences, finding the shortest answer takes too long to be worth it.
const MOST_EDITS: usize = 2000;

pub fn compare<'a>(old: &'a str, new: &'a str) -> Vec<Line<'a>> {
    let (a, b): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a_mid, b_mid) = (&a[start..], &b[start..]);
    let end = a_mid
        .iter()
        .rev()
        .zip(b_mid.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (a_mid, b_mid) = (&a_mid[..a_mid.len() - end], &b_mid[..b_mid.len() - end]);

    let mut out: Vec<_> = a[..start].iter().map(|l| Line::Same(l)).collect();
    out.extend(middle(a_mid, b_mid));
    out.extend(a[a.len() - end..].iter().map(|l| Line::Same(l)));
    out
}

fn middle<'a>(a: &[&'a str], b: &[&'a str]) -> Vec<Line<'a>> {
    let replace_all = || {
        let removed = a.iter().map(|l| Line::Removed(l));
        removed.chain(b.iter().map(|l| Line::Added(l))).collect()
    };
    if a.is_empty() || b.is_empty() {
        return replace_all();
    }

    let (n, m) = (a.len() as isize, b.len() as isize);
    let most = (a.len() + b.len()).min(MOST_EDITS) as isize;
    let offset = most + 1;
    let mut best = vec![0isize; (2 * most + 3) as usize];
    let mut history = Vec::new();

    for d in 0..=most {
        history.push(best[(offset - d - 1) as usize..=(offset + d + 1) as usize].to_vec());
        for k in (-d..=d).step_by(2) {
            let at = (offset + k) as usize;
            let down = k == -d || (k != d && best[at - 1] < best[at + 1]);
            let mut x = if down { best[at + 1] } else { best[at - 1] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            best[at] = x;
            if x >= n && y >= m {
                return trace(a, b, &history);
            }
        }
    }
    replace_all()
}

/// Follows the saved steps backwards to find which lines were kept.
fn trace<'a>(a: &[&'a str], b: &[&'a str], history: &[Vec<isize>]) -> Vec<Line<'a>> {
    let (mut x, mut y) = (a.len() as isize, b.len() as isize);
    let mut out = Vec::new();
    for (d, best) in history.iter().enumerate().rev() {
        let d = d as isize;
        let get = |k: isize| best[(k + d + 1) as usize];
        let k = x - y;
        let down = k == -d || (k != d && get(k - 1) < get(k + 1));
        let from_k = if down { k + 1 } else { k - 1 };
        let from_x = if d == 0 { 0 } else { get(from_k) };
        let from_y = if d == 0 { 0 } else { from_x - from_k };
        while x > from_x && y > from_y {
            x -= 1;
            y -= 1;
            out.push(Line::Same(a[x as usize]));
        }
        if d > 0 {
            if down {
                y -= 1;
                out.push(Line::Added(b[y as usize]));
            } else {
                x -= 1;
                out.push(Line::Removed(a[x as usize]));
            }
        }
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use Line::*;

    fn rebuild(lines: &[Line], old: bool) -> Vec<String> {
        let keep = |l: &Line| match l {
            Same(t) => Some(t.to_string()),
            Removed(t) if old => Some(t.to_string()),
            Added(t) if !old => Some(t.to_string()),
            _ => None,
        };
        lines.iter().filter_map(keep).collect()
    }

    #[test]
    fn finds_a_changed_line() {
        assert_eq!(
            compare("a\nb\nc", "a\nx\nc"),
            [Same("a"), Removed("b"), Added("x"), Same("c")]
        );
        assert_eq!(compare("", "a"), [Added("a")]);
        assert_eq!(compare("a", "a"), [Same("a")]);
    }

    #[test]
    fn random_scripts_can_always_be_rebuilt_with_the_fewest_edits() {
        let mut seed = 7u64;
        let mut random = |below: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % below
        };
        for _ in 0..2000 {
            let mut script = || {
                (0..random(12))
                    .map(|_| random(4).to_string())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let (old, new) = (script(), script());
            let lines = compare(&old, &new);
            let (a, b): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
            assert_eq!(rebuild(&lines, true), a);
            assert_eq!(rebuild(&lines, false), b);

            // Check against the slow, simple way of finding the longest common part.
            let mut table = vec![vec![0; b.len() + 1]; a.len() + 1];
            for i in 0..a.len() {
                for j in 0..b.len() {
                    table[i + 1][j + 1] = if a[i] == b[j] {
                        table[i][j] + 1
                    } else {
                        table[i][j + 1].max(table[i + 1][j])
                    };
                }
            }
            let kept = lines.iter().filter(|l| matches!(l, Same(_))).count();
            assert_eq!(kept, table[a.len()][b.len()]);
        }
    }
}
