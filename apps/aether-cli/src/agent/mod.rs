//! Control of AetherRS for AI agents and scripts: the `aether` command (cli.rs) and an MCP tool server over
//! standard input/output (mcp.rs). Both use the same actions (actions.rs for folders
//! and files, apps.rs for every app). File Explorer answers over window
//! messages of the same signed-in user (link.rs); nothing listens on the network.

pub mod actions;
pub mod apps;
pub mod cli;
pub use aether_shell_core::links::agent_json as json;
pub use aether_shell_core::links::agent_link as link;
pub mod mcp;
pub mod rpc;
mod watch;
