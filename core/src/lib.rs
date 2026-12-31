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
mod template;

pub use config::{Config, ConfigPatch, notification_url};
pub use dates::{Span, manual_date, target_date};
pub use duty::{Ambiguity, Assignment, AssignmentPlan, Preview, Table};
pub use legacy::migrate_v1;
pub use schedule::Schedule;
pub use service::{Entry, Expected, Options, Service, Source};
pub use sheets::{
    Action, Backup, Edit, EditRequest, EditResult, ImportPlan, Kind, Roster, Snapshot, Workbooks,
};

pub type Result<T> = std::result::Result<T, String>;
