#[cfg(unix)]
#[path = "board.rs"]
mod root;
#[cfg(unix)]
pub(crate) use root::*;
pub(crate) mod blockers;
// GO-ORBITTY-COMMAND-PARITY 61b: the board edits the drawer already had, as
// socket verbs (nest, unnest, title, planet, due, tags, subtasks, rating,
// needed later/skip). Same save door as kanban.add.
pub(crate) mod card_edit;
pub(crate) mod card_links;
pub(crate) mod needed_rules;
pub(crate) mod nextcard;
pub(crate) mod task;
pub(crate) mod todo_trees;

pub(crate) use card_edit::*;
