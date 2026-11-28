//! A tiny line-based unified diff generator.
//!
//! The editor only needs enough of a patch to feed the `Diff` component:
//! file headers, hunks with three lines of context, and the usual
//! ` `/`-`/`+` prefixed source lines. Very large inputs fall back to a single
//! replace-all hunk instead of allocating a quadratic LCS table.

/// Lines of unchanged context kept around every change.
const CONTEXT: usize = 3;

/// Above this many matrix cells the LCS table is skipped. A whole-file
/// replacement is still a correct diff, just less pleasant to read.
const MAX_MATRIX_CELLS: usize = 4_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Same,
    Delete,
    Insert,
}

struct Row<'a> {
    kind: Kind,
    text: &'a str,
    /// 1-based line number in the original file at this point.
    old_line: usize,
    /// 1-based line number in the modified file at this point.
    new_line: usize,
}

/// Build a unified diff for one file, or `None` when the texts are equal.
pub fn unified_diff(path: &str, old: &str, new: &str) -> Option<String> {
    if old == new {
        return None;
    }

    let old_lines = split_lines(old);
    let new_lines = split_lines(new);
    let rows = diff_rows(&old_lines, &new_lines);

    if rows.iter().all(|row| row.kind == Kind::Same) {
        return None;
    }

    let groups = hunk_groups(&rows);
    if groups.is_empty() {
        return None;
    }

    let mut out = String::new();
    out.push_str("--- a/");
    out.push_str(path);
    out.push('\n');
    out.push_str("+++ b/");
    out.push_str(path);
    out.push('\n');

    for (start, end) in groups {
        let old_count = rows[start..end]
            .iter()
            .filter(|row| row.kind != Kind::Insert)
            .count();
        let new_count = rows[start..end]
            .iter()
            .filter(|row| row.kind != Kind::Delete)
            .count();
        let first = &rows[start];
        let old_start = if old_count == 0 {
            first.old_line.saturating_sub(1)
        } else {
            first.old_line
        };
        let new_start = if new_count == 0 {
            first.new_line.saturating_sub(1)
        } else {
            first.new_line
        };

        out.push_str(&format!(
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
        ));
        for row in &rows[start..end] {
            out.push(match row.kind {
                Kind::Same => ' ',
                Kind::Delete => '-',
                Kind::Insert => '+',
            });
            out.push_str(row.text);
            out.push('\n');
        }
    }

    Some(out)
}

fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    lines
}

fn diff_rows<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<Row<'a>> {
    let (n, m) = (old.len(), new.len());

    if n.saturating_mul(m) > MAX_MATRIX_CELLS {
        let mut rows = Vec::with_capacity(n + m);
        let (mut old_line, mut new_line) = (1, 1);
        for line in old {
            rows.push(Row {
                kind: Kind::Delete,
                text: line,
                old_line,
                new_line,
            });
            old_line += 1;
        }
        for line in new {
            rows.push(Row {
                kind: Kind::Insert,
                text: line,
                old_line,
                new_line,
            });
            new_line += 1;
        }
        return rows;
    }

    let width = m + 1;
    let mut lcs = vec![0u32; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i * width + j] = if old[i] == new[j] {
                lcs[(i + 1) * width + j + 1] + 1
            } else {
                lcs[(i + 1) * width + j].max(lcs[i * width + j + 1])
            };
        }
    }

    let mut rows = Vec::with_capacity(n + m);
    let (mut i, mut j) = (0, 0);
    let (mut old_line, mut new_line) = (1, 1);

    while i < n && j < m {
        if old[i] == new[j] {
            rows.push(Row {
                kind: Kind::Same,
                text: old[i],
                old_line,
                new_line,
            });
            i += 1;
            j += 1;
            old_line += 1;
            new_line += 1;
        } else if lcs[(i + 1) * width + j] >= lcs[i * width + j + 1] {
            rows.push(Row {
                kind: Kind::Delete,
                text: old[i],
                old_line,
                new_line,
            });
            i += 1;
            old_line += 1;
        } else {
            rows.push(Row {
                kind: Kind::Insert,
                text: new[j],
                old_line,
                new_line,
            });
            j += 1;
            new_line += 1;
        }
    }

    while i < n {
        rows.push(Row {
            kind: Kind::Delete,
            text: old[i],
            old_line,
            new_line,
        });
        i += 1;
        old_line += 1;
    }
    while j < m {
        rows.push(Row {
            kind: Kind::Insert,
            text: new[j],
            old_line,
            new_line,
        });
        j += 1;
        new_line += 1;
    }

    rows
}

/// Group changed rows into hunks, keeping `CONTEXT` unchanged rows around
/// them and merging groups separated by at most twice that many unchanged
/// rows.
fn hunk_groups(rows: &[Row<'_>]) -> Vec<(usize, usize)> {
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;

    while i < rows.len() {
        if rows[i].kind == Kind::Same {
            i += 1;
            continue;
        }

        let first_change = i;
        let mut last_change = i;
        let mut j = i;

        while j < rows.len() {
            if rows[j].kind != Kind::Same {
                last_change = j;
            } else if j - last_change > 2 * CONTEXT {
                break;
            }
            j += 1;
        }

        let start = first_change.saturating_sub(CONTEXT);
        let end = (last_change + 1 + CONTEXT).min(rows.len());

        if let Some(previous) = groups.last_mut()
            && start <= previous.1
        {
            previous.1 = previous.1.max(end);
        } else {
            groups.push((start, end));
        }

        i = j.max(first_change + 1);
    }

    groups
}

#[cfg(test)]
mod tests {
    use super::unified_diff;

    #[test]
    fn identical_text_has_no_patch() {
        assert!(unified_diff("a.rs", "one\ntwo\n", "one\ntwo\n").is_none());
    }

    #[test]
    fn single_change_produces_a_parseable_hunk() {
        let patch = unified_diff("a.rs", "one\ntwo\nthree\n", "one\nTWO\nthree\n").unwrap();
        assert!(patch.contains("--- a/a.rs"));
        assert!(patch.contains("+++ b/a.rs"));
        assert!(patch.contains("@@ -1,3 +1,3 @@"));
        assert!(patch.contains("-two"));
        assert!(patch.contains("+TWO"));
    }

    #[test]
    fn insertion_into_empty_file_uses_zero_start() {
        let patch = unified_diff("new.rs", "", "hello\n").unwrap();
        assert!(patch.contains("@@ -0,0 +1,1 @@"), "{patch}");
    }
}
