//! Omnimea core on top of the vault: record model (`docs/records.md`) and imports.

pub mod clients;
pub mod device;
pub mod keys;
pub mod model;
pub mod pace;
pub mod remote;
pub mod sftp;
pub mod ssh;
pub mod ssh_config;
pub mod sync;
pub mod tmux;
pub mod tunnel;
pub mod webdav;

pub mod acp;
pub mod detect;
pub mod git;
pub mod herdr;
pub mod password;
pub mod quick;
pub mod wake;
