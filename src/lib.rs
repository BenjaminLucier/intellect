//! A minimal, pluggable skeleton for building agentic applications.
//!
//! The crate is a few traits and one small implementation of each. Everything else, from a data
//! extractor to a coding harness, is put together from them.
//!
//! The [book](https://benjaminlucier.github.io/intellect/) explains each part, with examples
//! that run; these pages are the reference for every item.
//!
//! | Trait | What it is | Shipped |
//! |---|---|---|
//! | [`Model`] | one request in, one reply out | `Completions` (the `completions` feature) |
//! | [`Embed`] | texts in, vectors out | `Completions` |
//! | [`Tool`], [`Tools`] | what the model can call | [`FnTool`], [`SubAgent`], `Mcp` (the `mcp` feature) |
//! | [`Hook`] | watches and steers a run | [`Persist`], [`DropOldest`], [`Summarize`] |
//! | [`Store`] | where threads are kept | [`MemoryStore`] |
//!
//! An [`Agent`] runs the loop: call the model, run the tools it asks for, until it answers. A
//! [`Thread`] is one conversation, with your own state, and holds everything a run needs.
//!
//! There are three ways to build on these:
//!
//! - **Wrap.** A type that holds a [`Model`] and is a [`Model`], or holds [`Tools`] and is
//!   [`Tools`]: caching, fallbacks, and the shipped `Retry` and `Timeout` (the `tokio` feature).
//! - **Combine.** [`Agent::tool`], [`Agent::tools`] and [`Agent::hook`] add to what an agent has.
//!   An agent is itself a tool ([`Agent::into_tool`]).
//! - **Steer.** A [`Hook`] sees every step, and can change it, refuse it or pause the run for a
//!   person. It also gets each reply as it is written, from an agent that streams
//!   ([`Agent::streaming`]).
//!
//! Text only: there are no image, audio or video types. The core needs no async runtime; tool
//! calls that a model makes together run at the same time on the task that awaits the run.
//!
//! # Features
//!
//! - `completions`, off by default: `Completions`, a [`Model`] and [`Embed`] for any server that
//!   speaks the `OpenAI` chat completions format. Adds reqwest, which runs on Tokio.
//! - `macros`, off by default: the `#[tool]` attribute, which makes a tool of a function. Turns
//!   on `schemars`.
//! - `mcp`, off by default: `Mcp`, which gives an agent the tools of a Model Context Protocol
//!   server, reached over HTTP or run as a command. Adds rmcp, the official SDK, which runs on
//!   Tokio.
//! - `schemars`, off by default: `tool` and `Agent::extract`, which work out JSON Schemas from
//!   Rust types.
//! - `tokio`, off by default: `Retry` and `Timeout`, which wrap a [`Model`], an [`Embed`], a
//!   [`Tool`] or [`Tools`] to try a failed call again and to give up on a slow one.

#![cfg_attr(docsrs, feature(doc_cfg))]

mod agent;
mod compact;
#[cfg(feature = "completions")]
mod completions;
mod error;
mod hook;
mod join;
#[cfg(feature = "macros")]
mod macros;
#[cfg(feature = "mcp")]
mod mcp;
mod message;
mod model;
mod request;
#[cfg(feature = "tokio")]
mod retry;
mod store;
mod thread;
#[cfg(feature = "tokio")]
mod timeout;
mod tool;

pub use agent::{Agent, Outcome, SubAgent};
pub use compact::{DropOldest, Summarize};
#[cfg(feature = "completions")]
#[cfg_attr(docsrs, doc(cfg(feature = "completions")))]
pub use completions::Completions;
pub use error::Error;
pub use hook::{Decision, Hook};
#[cfg(feature = "macros")]
#[doc(hidden)]
pub use macros::__private;
#[cfg(feature = "macros")]
#[cfg_attr(docsrs, doc(cfg(feature = "macros")))]
pub use macros::tool;
#[cfg(feature = "mcp")]
#[cfg_attr(docsrs, doc(cfg(feature = "mcp")))]
pub use mcp::{Mcp, McpTools};
pub use message::{Assistant, Message, Reasoning, ToolCall, ToolResult};
pub use model::{Delta, DeltaSink, Embed, Model};
pub use request::{Output, Request, Response, Usage};
#[cfg(feature = "tokio")]
#[cfg_attr(docsrs, doc(cfg(feature = "tokio")))]
pub use retry::{Backoff, Doubling, Retry};
#[cfg(feature = "mcp")]
#[cfg_attr(docsrs, doc(cfg(feature = "mcp")))]
pub use rmcp;
pub use store::{MemoryStore, Persist, Store};
pub use thread::{State, Thread};
#[cfg(feature = "tokio")]
#[cfg_attr(docsrs, doc(cfg(feature = "tokio")))]
pub use timeout::Timeout;
#[cfg(feature = "schemars")]
pub use tool::tool;
pub use tool::{Context, FnTool, One, Tool, ToolSpec, Tools};
