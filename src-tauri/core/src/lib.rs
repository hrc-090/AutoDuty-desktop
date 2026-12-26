//! AutoDuty domain logic. No WebView, shell or Electron dependencies.
mod config;
mod dates;
mod duty;
mod excel;
mod legacy;
mod schedule;
mod service;
mod sheets;
mod storage;

pub use config::{Config, ConfigPatch};
pub use dates::{Span, target_date};
pub use duty::{Ambiguity, Preview, Table};
pub use legacy::migrate_v1;
pub use schedule::Schedule;
pub use service::{Entry, Expected, Options, Service, Source};
pub use sheets::{Action, Edit, EditRequest, EditResult, Kind, Snapshot, Workbooks};

pub type Result<T> = std::result::Result<T, String>;
