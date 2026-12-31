//! Commit message generation for the commit box.
//!
//! The settings live in `commit.json` in the data directory. Messages come from an OpenAI-compatible chat API or from an AI agent the caller runs.
mod client;
mod config;
mod prompt;

pub use client::{generate, generate_metered, generate_with_agent, generate_with_status, ApiCall, ApiUsage};
pub use config::{
  config_path, Config, Source, API_KEY_REF, DEFAULT_INSTRUCTIONS, DEFAULT_LANGUAGE, DEFAULT_MAX_INPUT_TOKENS, DEFAULT_MODEL, LANGUAGES, MODELS,
  TOKEN_LIMITS,
};
pub use prompt::{estimate_tokens, fallback_message, parse_message, shorten_files, split_diff, system_prompt, Message};
pub use ws_activity::{scan_diff, Finding};
