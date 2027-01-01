//! Git access for the app. Never depends on the interface.

// Trusted repositories, and the `git` command that keeps the others from running their own programs.
mod guard;
pub use guard::set_trusted_projects;

// Snapshots of the working tree that can be put back.
mod checkpoint;
mod coverage;
pub use checkpoint::{drop_checkpoints, take_checkpoint};

// Putting files back from a snapshot, and recovering what that replaced.
mod restore;
pub use restore::{
  content_name, preview_restore, recover_files, restore_checkpoint, restore_reviewed, RestoreFailure, RestorePatch, RestorePreview, Restored,
};

// Whether finished work reached `origin`.
mod pushed;
pub use pushed::pushed_work;

// Stopping a running `git` program.
mod cancel;
pub use cancel::{with_cancel, CancelToken, CANCELLED};

// Commit message rules, commit signing, and the hooks of a repository.
mod message;
pub use message::check_conventional;
// Signing settings and hooks.
mod policy;
pub use policy::{hooks, set_hook_enabled, set_signing, signing, Hook, Signing, SigningFormat};

// State names and recovery steps for maintenance done from another device.
mod maintenance;
pub use maintenance::{create_branch_at, git_directory, is_trusted_repository, require_no_operation, tag_id, worktree_state};

// Listing and updating submodules.
mod submodules;
pub use submodules::{submodules, update_submodules, SubmoduleInfo, SubmoduleState};
// Searching commits by message or by the text they changed.
mod search;
pub use search::{search_commits, FoundCommit, SearchKind, SEARCH_LIMIT};
// Narrowing down the commit that broke something.
mod bisect;
pub use bisect::{bisect_found, bisect_mark, bisect_reset, bisect_start, bisect_state, Bisect, Mark};
mod lfs;
pub use lfs::{lfs, lfs_pull, lfs_track, parse_lfs_files, parse_lfs_patterns, Lfs, LfsFile};
mod stash;
pub use stash::{apply_stash, drop_stash, stash_patch, stashes, StashEntry, LARGEST_STASH_PATCH};
mod health;
pub use health::{repository_health, Finding};
mod patch;
pub use patch::{apply_patch, changes_patch, commit_patch, patch_files, preview_patch, PatchFile, PatchPreview, LARGEST_PATCH};
mod permalink;
pub use permalink::{permalink_source, permalink_source_for_selection, PermalinkSource, Selection};
mod graph;
pub use graph::{graph, lay_out, Edge, GraphRow, GRAPH_LIMIT};
mod reflog;
pub use reflog::{lost_commits, reflog, ReflogEntry};
// Local tags.
mod tags;
pub use tags::{create_annotated_tag, create_tag, delete_tag, tags, Tag};

pub mod conflict_markers;
pub mod editor_diff;

mod branch;
pub use branch::{
  branch_entries, create_branch_with, delete_branch, delete_merged_branch, delete_remote_branch, discard_stash, discard_stash_by_id, has_changes,
  has_stash, rename_branch, restore_stash, restore_stash_by_id, stash_changes, stash_ids, switch_branch_with, upstream_remote, BranchEntry, Changes,
  SWITCH_OVERWRITE,
};

mod commit;
pub use commit::{amend_commit, commit, commit_staged, CommitOutcome};

mod commit_actions;
pub use commit_actions::{add_to_gitignore, branch_from_commit, cherry_pick, revert_commit};

mod compare;

// Work of a conversation on a branch of its own, made and merged without a checkout.
mod work_branch;
pub use work_branch::{
  behind_origin, branch_changes, branch_file_diff, branch_file_patch, branch_message, branch_tip, bring_work_back, discard_work, fast_forward,
  has_branch, has_commits, is_empty_branch, main_branch, merge_work_branch, missing_on_branch, next_work_branch, place_empty_branch, plan_discard,
  prepare_base_resolution, prepare_branch_commit, prepare_combination, prepare_resolution, prepare_work_commit, project_code, push_work,
  remote_branch_tip, remote_conflicts, remote_default_tip, repository_root, review_branch, set_work_aside, unpushed_fork_point, BaseResolution,
  BehindBase, BranchChange, BranchCommit, BranchMerge, BranchReview, Combination, DiscardPlan, Discarded, MovedWork, Resolution, Source, ThreadWork,
  Version, WorkCommit,
};

// A HEAD that names a missing branch, and what puts it right.
mod head_repair;
pub use head_repair::{head_repair, repair_head, HeadRepair};

// Commit lists, file history and single commits.
mod history;
pub(crate) use history::commit_info;
pub use history::{commit_detail, commit_file_diff, file_history, history, history_stamp, CommitDetail, CommitInfo};

mod history_edit;
mod linked;
pub use linked::{linked_checkouts, main_checkout, Checkout};
mod merge;
mod operation;
// Finishing a stopped operation from another device, and what a merge would conflict in.
mod conflict_resolve;
pub use conflict_resolve::{
  commit_id, conflict_working_file, operation_state, predicted_conflicts, resolve_with_side, resolve_with_text, ConflictEntry, OperationState,
  WorkingFile,
};
mod staging;
pub use staging::{change_index, change_index_hunks, staging_diff, HunkSpan, StageDiff, StageSide};

// Staging, committing and publishing what a person has reviewed.
mod reviewed;
pub use reviewed::{
  commit_reviewed, fetch_reviewed, pull_reviewed, push_reviewed, remote_address, repository_state, reviewed_diff, stage_reviewed, staged_patch,
  without_logins, CommitLine, Refusal, RefusalCode, RemoteTarget, RepositoryState, ReviewedDiff, SideChange, PREVIEW_COMMITS,
};

pub use history_edit::{
  commit_sequence, history_head, rebase_onto, reset_to_commit, rewrite_commit_sequence, CommitSequence, HistoryHead, ResetMode, RewriteCommit,
};
pub use operation::{operation, resume_operation, Operation, OperationStep};

pub mod shell_path;
pub use merge::{
  conflict_versions, read_merge, start_merge, start_merge_over_local_changes, unresolved_conflicts, ConflictKind, ConflictVersions, MergeOutcome,
  MergeSide, MergeState,
};

pub use compare::{compare, compare_choices, merge_branch, BranchChoices, BranchRef, Comparison};

// The working tree's state: what changed, what waits to be synchronized and what is ignored.
mod status;
pub use status::{checked_out_branch, line_counts, quick_status, summary, Change, ChangeKind, IgnoreRules, Summary, Sync};

// Which conversation changed what in a folder they share.
mod claims;
pub use claims::{part_line_counts, version_diff, version_line_counts, FolderWatch, Part};

// Patches and file versions of the working tree.
mod diff;
pub use diff::{
  all_changes_diff, changes_since, diff_files, file_diff, file_versions, file_versions_with_original, renamed_file_diff, workdir_file, FileVersions,
};
// Shared with the other modules of the crate.
pub(crate) use diff::{patch_text, WHOLE_FILE};

// Changes to the working tree a person asks for: discarding, and creating or switching branches.
mod worktree_edit;
pub use worktree_edit::{branches, check_new_branch, create_branch, discard_changes, discard_many, switch_branch};

// Running the `git` program: credentials, progress, cancellation and messages a person can act on.
mod command;
pub use command::{
  Credentials, CREDENTIAL_HELPER, FETCH_FIRST, LOCAL_CHANGES_IN_THE_WAY, NO_LOGIN, TOKEN_REFUSED, UNTRUSTED_LOGIN, WORKFLOWS_REFUSED,
};
// Shared with the other modules of the crate.
pub(crate) use command::{describe_git, describe_output, finish, last_line, overwritten_files_message, run_git, with_login};

// Where a repository's files are.
mod places;
pub use places::{repository_places, RepositoryPlaces};

// What is kept of a command's output.
mod output_tail;
pub use output_tail::{OutputTail, HEAD_LIMIT, LINE_LIMIT, OMITTED, TAIL_LIMIT};

// The branch of a folder, read without opening the repository.
mod folder_branch;
pub use folder_branch::folder_branch;

// Operations with a remote, and the address of it.
mod remote;
pub use remote::{
  branch_is_gone, clone, clone_with_progress, fetch, merged_on_remote, pull, pull_over_local_changes, push, push_branch, remote_count, remote_url,
  repository_name, set_remote_url, undo_commit,
};
// Shared with the other modules of the crate.
pub(crate) use remote::on_remote;

// A push that says whether the remote took it, apart from refreshing what is known here.
mod publish;
pub use publish::{publish, publish_branch, push_place, refresh_destination, Destination, PushOutcome, PushPlace, UNCONFIRMED};
// Shared with the other modules of the crate.
pub(crate) use publish::publish_commit;

// Small reads of a repository: its last commit, authors, line history and where repositories are.
mod inspect;
pub use inspect::{create_project, find_repositories, head_id, head_message, head_summary, recent_authors};
