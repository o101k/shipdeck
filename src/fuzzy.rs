/// Result of a fuzzy match against a target string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzyMatch {
    pub score: i32,
    pub indices: Vec<usize>,
}

/// Pure-Rust subsequence fuzzy matcher with ranking bonuses for consecutive matches,
/// word boundaries (`-`, `_`, `/`, space, camelCase), and start-of-string hits.
pub fn fuzzy_match(query: &str, target: &str) -> Option<FuzzyMatch> {
    let q_trimmed = query.trim();
    if q_trimmed.is_empty() {
        return Some(FuzzyMatch {
            score: 0,
            indices: Vec::new(),
        });
    }

    let query_chars: Vec<char> = q_trimmed.chars().collect();
    let target_chars: Vec<char> = target.chars().collect();

    if query_chars.len() > target_chars.len() {
        return None;
    }

    let mut indices = Vec::with_capacity(query_chars.len());
    let mut t_idx = 0usize;

    for &qc in &query_chars {
        let qc_lower = qc.to_ascii_lowercase();
        let mut found = None;
        while t_idx < target_chars.len() {
            let tc = target_chars[t_idx];
            if tc.to_ascii_lowercase() == qc_lower {
                found = Some(t_idx);
                t_idx += 1;
                break;
            }
            t_idx += 1;
        }
        let idx = found?;
        indices.push(idx);
    }

    // Also try a boundary-preferring pass if a simple greedy left-to-right pass skipped
    // an exact word-boundary hit later; keep whichever yields the higher score.
    let greedy_score = score_match(&query_chars, &target_chars, &indices);
    if let Some(boundary_indices) = find_boundary_preferred(&query_chars, &target_chars) {
        let boundary_score = score_match(&query_chars, &target_chars, &boundary_indices);
        if boundary_score > greedy_score {
            return Some(FuzzyMatch {
                score: boundary_score,
                indices: boundary_indices,
            });
        }
    }

    Some(FuzzyMatch {
        score: greedy_score,
        indices,
    })
}

fn find_boundary_preferred(query_chars: &[char], target_chars: &[char]) -> Option<Vec<usize>> {
    let mut indices = Vec::with_capacity(query_chars.len());
    let mut start = 0usize;

    for (qi, &qc) in query_chars.iter().enumerate() {
        let qc_lower = qc.to_ascii_lowercase();
        let remaining_needed = query_chars.len() - qi - 1;
        let max_search = target_chars.len().saturating_sub(remaining_needed);

        let mut best_pos = None;
        let mut best_local = i32::MIN;

        for pos in start..max_search {
            let tc = target_chars[pos];
            if tc.to_ascii_lowercase() != qc_lower {
                continue;
            }
            let mut local = 0i32;
            if pos == 0 {
                local += 25;
            } else if is_word_boundary(target_chars[pos - 1], tc) {
                local += 20;
            }
            if let Some(&prev_idx) = indices.last()
                && pos == prev_idx + 1
            {
                local += 18;
            }
            if tc == qc {
                local += 2;
            }
            if local > best_local {
                best_local = local;
                best_pos = Some(pos);
            }
            // Early exit if we found an optimal consecutive or boundary match right away.
            if local >= 20 {
                break;
            }
        }

        let pos = best_pos?;
        indices.push(pos);
        start = pos + 1;
    }

    Some(indices)
}

fn is_word_boundary(prev: char, curr: char) -> bool {
    matches!(prev, '-' | '_' | '/' | '.' | ' ' | ':')
        || (prev.is_ascii_lowercase() && curr.is_ascii_uppercase())
}

fn score_match(query_chars: &[char], target_chars: &[char], indices: &[usize]) -> i32 {
    let mut score: i32 = 0;
    let mut consecutive_run = 0i32;

    for (qi, &ti) in indices.iter().enumerate() {
        score += 10;

        // Exact case bonus.
        if target_chars[ti] == query_chars[qi] {
            score += 2;
        }

        // Start-of-string bonus.
        if ti == 0 {
            score += 18;
        } else if is_word_boundary(target_chars[ti - 1], target_chars[ti]) {
            score += 14;
        }

        // Consecutive match bonus (escalating).
        if qi > 0 && ti == indices[qi - 1] + 1 {
            consecutive_run += 1;
            score += 12 + (consecutive_run * 4);
        } else {
            consecutive_run = 0;
            if qi > 0 {
                let gap = (ti - indices[qi - 1] - 1) as i32;
                score -= gap.min(8);
            }
        }
    }

    // Mild preference for shorter targets when scores otherwise tie.
    score -= (target_chars.len() as i32) / 4;
    score
}
