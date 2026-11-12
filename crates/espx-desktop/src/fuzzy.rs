use std::cmp::Reverse;

const MATCH: i32 = 16;
const WORD_START: i32 = 32;
const CONSECUTIVE: i32 = 24;
const GAP_START: i32 = 6;
const GAP_EXTENSION: i32 = 1;
const LEADING_GAP: i32 = 1;
const LEADING_GAP_LIMIT: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub candidate: usize,
    pub score: i32,
    pub positions: Vec<usize>,
}

#[derive(Clone, Copy)]
struct Step {
    score: i32,
    from: usize,
}

impl Step {
    fn better(self, other: Option<Step>) -> Step {
        match other {
            Some(other) if other.score > self.score => other,
            Some(_) | None => self,
        }
    }
}

pub fn rank<'a>(query: &str, candidates: impl IntoIterator<Item = &'a str>) -> Vec<Match> {
    let needle: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).collect();
    if needle.is_empty() {
        return candidates
            .into_iter()
            .enumerate()
            .map(|(candidate, _)| Match {
                candidate,
                score: 0,
                positions: Vec::new(),
            })
            .collect();
    }
    let mut found: Vec<(Match, usize)> = candidates
        .into_iter()
        .enumerate()
        .filter_map(|(candidate, text)| {
            let (score, positions) = align(&needle, text)?;
            let length = text.chars().count();
            Some((
                Match {
                    candidate,
                    score,
                    positions,
                },
                length,
            ))
        })
        .collect();
    found.sort_by_key(|(found, length)| (Reverse(found.score), *length, found.candidate));
    found.into_iter().map(|(found, _)| found).collect()
}

fn align(needle: &[char], candidate: &str) -> Option<(i32, Vec<usize>)> {
    let characters: Vec<(usize, char)> = candidate.char_indices().collect();
    let bonuses: Vec<i32> = (0..characters.len())
        .map(|index| bonus(&characters, index))
        .collect();
    let mut rows: Vec<Vec<Option<Step>>> = Vec::with_capacity(needle.len());
    for (row, &wanted) in needle.iter().enumerate() {
        let previous = row.checked_sub(1).and_then(|above| rows.get(above));
        let mut cells = Vec::with_capacity(characters.len());
        let mut gap: Option<Step> = None;
        for (column, &(_, character)) in characters.iter().enumerate() {
            let reach = match previous {
                None => Some(Step {
                    score: -LEADING_GAP * leading(column),
                    from: column,
                }),
                Some(above) => {
                    if let Some(skipped) = column.checked_sub(2) {
                        let opened = cell(above, skipped).map(|step| Step {
                            score: step.score - GAP_START,
                            from: skipped,
                        });
                        let extended = gap.map(|step| Step {
                            score: step.score - GAP_EXTENSION,
                            from: step.from,
                        });
                        gap = match (extended, opened) {
                            (Some(extended), opened) => Some(extended.better(opened)),
                            (None, opened) => opened,
                        };
                    }
                    let adjacent = column.checked_sub(1).and_then(|before| {
                        cell(above, before).map(|step| Step {
                            score: step.score + CONSECUTIVE,
                            from: before,
                        })
                    });
                    match (adjacent, gap) {
                        (Some(adjacent), gap) => Some(adjacent.better(gap)),
                        (None, gap) => gap,
                    }
                }
            };
            let bonus = bonuses.get(column).copied().unwrap_or(0);
            cells.push(reach.filter(|_| same(wanted, character)).map(|step| Step {
                score: step.score + MATCH + bonus,
                from: step.from,
            }));
        }
        rows.push(cells);
    }
    let last = rows.last()?;
    let (mut column, best) = last
        .iter()
        .enumerate()
        .filter_map(|(column, step)| step.map(|step| (column, step)))
        .fold(
            None,
            |best: Option<(usize, Step)>, (column, step)| match best {
                Some((_, kept)) if kept.score >= step.score => best,
                Some(_) | None => Some((column, step)),
            },
        )?;
    let mut positions = vec![0; needle.len()];
    for row in (0..rows.len()).rev() {
        let step = rows.get(row).and_then(|cells| cell(cells, column))?;
        positions[row] = characters.get(column)?.0;
        column = step.from;
    }
    Some((best.score, positions))
}

fn cell(cells: &[Option<Step>], column: usize) -> Option<Step> {
    cells.get(column).copied().flatten()
}

fn leading(column: usize) -> i32 {
    i32::try_from(column.min(LEADING_GAP_LIMIT)).unwrap_or(0)
}

fn bonus(characters: &[(usize, char)], index: usize) -> i32 {
    let Some(&(_, current)) = characters.get(index) else {
        return 0;
    };
    let previous = index
        .checked_sub(1)
        .and_then(|before| characters.get(before));
    match previous {
        None => WORD_START,
        Some(&(_, previous)) if !previous.is_alphanumeric() && current.is_alphanumeric() => {
            WORD_START
        }
        Some(&(_, previous)) if previous.is_lowercase() && current.is_uppercase() => WORD_START,
        Some(_) => 0,
    }
}

fn same(wanted: char, character: char) -> bool {
    wanted == character || wanted.to_lowercase().eq(character.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels<'a>(query: &str, candidates: &[&'a str]) -> Vec<&'a str> {
        rank(query, candidates.iter().copied())
            .into_iter()
            .map(|found| candidates[found.candidate])
            .collect()
    }

    fn positions(query: &str, candidate: &str) -> Option<Vec<usize>> {
        rank(query, [candidate])
            .into_iter()
            .next()
            .map(|found| found.positions)
    }

    #[test]
    fn an_empty_query_keeps_every_candidate_in_order() {
        let found = rank("", ["Toggle sidebar", "Open folder…", "Quit espx"]);
        assert_eq!(
            found
                .iter()
                .map(|found| found.candidate)
                .collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert!(found
            .iter()
            .all(|found| found.score == 0 && found.positions.is_empty()));
        assert_eq!(rank("   ", ["a", "b"]).len(), 2);
    }

    #[test]
    fn candidates_without_the_subsequence_are_dropped() {
        assert!(rank("xyz", ["Toggle sidebar"]).is_empty());
        assert!(rank("ba", ["ab"]).is_empty());
        assert!(rank("aa", ["a"]).is_empty());
        assert!(rank("a", [""]).is_empty());
    }

    #[test]
    fn matching_ignores_case() {
        assert_eq!(positions("RUN", "Run blinky"), Some(vec![0, 1, 2]));
        assert_eq!(positions("tdm", "Toggle Dark Mode"), Some(vec![0, 7, 12]));
    }

    #[test]
    fn whitespace_in_the_query_is_ignored() {
        assert_eq!(
            positions("go home", "Go to Home"),
            Some(vec![0, 1, 6, 7, 8, 9])
        );
    }

    #[test]
    fn word_starts_beat_earlier_letters_inside_a_word() {
        assert_eq!(positions("b", "Abc Board"), Some(vec![4]));
        assert_eq!(positions("gtb", "Go to board"), Some(vec![0, 3, 6]));
        assert_eq!(positions("cp", "CommandPalette"), Some(vec![0, 7]));
        assert_eq!(positions("fo", "Open folder"), Some(vec![5, 6]));
    }

    #[test]
    fn the_best_alignment_wins_over_the_first_one() {
        let candidate = "Reset c6 · Erase flash on c6…";
        let start = candidate.find("Erase").unwrap();
        assert_eq!(
            positions("erase", candidate),
            Some((start..start + 5).collect())
        );
    }

    #[test]
    fn positions_are_byte_offsets_of_the_matched_characters() {
        assert_eq!(positions("éö", "Café ö"), Some(vec![3, 6]));
        assert_eq!(positions("…", "Open folder…"), Some(vec![11]));
    }

    #[test]
    fn consecutive_matches_score_higher_than_scattered_ones() {
        let together = rank("st", ["Stop blinky"]).remove(0).score;
        let apart = rank("st", ["Show shortcuts"]).remove(0).score;
        assert!(together > apart);
        assert_eq!(
            labels("st", &["Show shortcuts", "Reset board", "Stop blinky"]),
            ["Stop blinky", "Show shortcuts", "Reset board"]
        );
    }

    #[test]
    fn ties_go_to_the_shorter_candidate_then_the_earlier_one() {
        assert_eq!(
            labels(
                "tog",
                &[
                    "Go to Toolchain",
                    "Toggle dark mode",
                    "Toggle sidebar",
                    "Stop blinky"
                ]
            ),
            ["Toggle sidebar", "Toggle dark mode"]
        );
        let found = rank("run", ["Run alpha", "Run gamma"]);
        assert_eq!(
            found
                .iter()
                .map(|found| found.candidate)
                .collect::<Vec<_>>(),
            [0, 1]
        );
    }

    #[test]
    fn a_prefix_beats_the_same_letters_later_on() {
        assert_eq!(
            labels("reset", &["Erase flash… then reset", "Reset c6-devkit"]),
            ["Reset c6-devkit", "Erase flash… then reset"]
        );
    }
}
