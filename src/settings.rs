//! Installation preferences use a different namespace and database from issues,
//! accounts, and the service listener. Only these typed display values are portable.
use crate::{
    config_cli::{self, Decision},
    config_store::{Intent, Plan, Status, Store},
    database::Database,
    product_settings::{
        Change, ChoiceOption, Constraint, Field, FieldValue, Product, Snapshot, validate_changes,
    },
};
use clap::{Args as ClapArgs, Subcommand, ValueEnum};
use rustix::fs::{FlockOperation, Mode, OFlags, flock, open};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
};

pub use crate::config_store::Error;
const VIEW: &str = "dashboard.default_view";
const SUMMARY: &str = "dashboard.expand_mobile_summary";

#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum View {
    #[default]
    Board,
    Attention,
}

impl View {
    fn id(self) -> &'static str {
        match self {
            Self::Board => "board",
            Self::Attention => "attention",
        }
    }
}

#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    pub default_view: View,
    pub expand_mobile_summary: bool,
}

impl Preferences {
    fn snapshot(self) -> Snapshot {
        Snapshot {
            fields: vec![
                Field {
                    id: VIEW.into(),
                    label: "Default workspace view".into(),
                    value: FieldValue::Choice(self.default_view.id().into()),
                    constraint: Constraint::Choice {
                        options: [
                            (View::Board, "Issue board"),
                            (View::Attention, "Needs attention"),
                        ]
                        .into_iter()
                        .map(|(view, label)| ChoiceOption {
                            id: view.id().into(),
                            label: label.into(),
                        })
                        .collect(),
                    },
                    restart_required: false,
                },
                Field {
                    id: SUMMARY.into(),
                    label: "Expand the issue summary on phones".into(),
                    value: FieldValue::Boolean(self.expand_mobile_summary),
                    constraint: Constraint::Boolean,
                    restart_required: false,
                },
            ],
        }
    }

    fn edited(mut self, changes: &[Change]) -> Result<Self, Error> {
        if changes.is_empty() {
            return Ok(self);
        }
        validate_changes(&self.snapshot(), changes).map_err(|_| Error::Invalid)?;
        for change in changes {
            match (change.field.as_str(), &change.value) {
                (SUMMARY, FieldValue::Boolean(expand)) => self.expand_mobile_summary = *expand,
                (VIEW, FieldValue::Choice(value)) if value == View::Board.id() => {
                    self.default_view = View::Board
                }
                (VIEW, FieldValue::Choice(value)) if value == View::Attention.id() => {
                    self.default_view = View::Attention
                }
                _ => return Err(Error::Invalid),
            }
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Saved {
    pub revision: i64,
    pub preferences: Preferences,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u8,
    preferences: Preferences,
}

#[derive(Clone)]
pub struct Installation {
    board: PathBuf,
    root: PathBuf,
    instance: String,
    board_identity: (u64, u64),
}

impl Installation {
    pub fn new(board: &Path) -> Result<Self, Error> {
        let board = std::path::absolute(board).map_err(|_| Error::Unsafe)?;
        let root = board.parent().ok_or(Error::Unsafe)?.to_path_buf();
        // The separate Local driver owns custody and physical root checks.
        crate::config_sqlite::check_root(&root)?;
        let file = board.file_name().ok_or(Error::Unsafe)?;
        let hash = format!("{:x}", Sha256::digest(file.as_bytes()));
        let board_identity = Self::private_board_identity(&board)?;
        Ok(Self {
            board,
            root,
            instance: hash[..32].to_owned(),
            board_identity,
        })
    }

    fn private_board_identity(board: &Path) -> Result<(u64, u64), Error> {
        let meta = std::fs::symlink_metadata(board).map_err(|_| Error::Unsafe)?;
        if !meta.is_file()
            || meta.uid() != rustix::process::geteuid().as_raw()
            || meta.mode() & 0o077 != 0
            || meta.nlink() != 1
        {
            return Err(Error::Unsafe);
        }
        Ok((meta.dev(), meta.ino()))
    }

    fn identity(&self) -> Result<(u64, u64), Error> {
        let current = Self::private_board_identity(&self.board)?;
        (current == self.board_identity)
            .then_some(current)
            .ok_or(Error::Unsafe)
    }

    fn lock(&self) -> Result<File, Error> {
        let expected = crate::config_sqlite::check_root(&self.root)?;
        let directory = File::from(
            open(
                &self.root,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| Error::Unsafe)?,
        );
        let metadata = directory.metadata().map_err(|_| Error::Unsafe)?;
        if (metadata.dev(), metadata.ino()) != expected {
            return Err(Error::Unsafe);
        }
        flock(&directory, FlockOperation::NonBlockingLockExclusive).map_err(|_| Error::Conflict)?;
        Ok(directory)
    }

    fn native(&self) -> Result<Database<'static>, Error> {
        self.identity()?;
        crate::config_sqlite::database(&self.root, Product::Workboard)
    }

    fn preference_scope(&self) -> String {
        format!("preferences-{}", self.instance)
    }

    pub(crate) async fn saved(&self) -> Result<Saved, Error> {
        let some = self.native()?.read(&self.preference_scope()).await?;
        let Some(record) = some else {
            return Ok(Saved {
                revision: 0,
                preferences: Preferences::default(),
            });
        };
        let doc: Document =
            serde_json::from_str(&record.document).map_err(|_| Error::Incompatible)?;
        if doc.version != 1 {
            return Err(Error::Incompatible);
        }
        Ok(Saved {
            revision: record.revision,
            preferences: doc.preferences,
        })
    }

    async fn publish(&self, saved: Saved, preferences: Preferences) -> Result<Saved, Error> {
        if saved.preferences == preferences {
            return Ok(saved);
        }
        let doc = serde_json::to_string(&Document {
            version: 1,
            preferences,
        })
        .map_err(|_| Error::Invalid)?;
        let revision = (saved.revision > 0).then_some(saved.revision);
        let record = self
            .native()?
            .compare_and_set(&self.preference_scope(), revision, &doc)
            .await?;
        Ok(Saved {
            revision: record.revision,
            preferences,
        })
    }

    pub(crate) async fn update(
        &self,
        revision: i64,
        preferences: Preferences,
        authorized: impl AsyncFnOnce() -> bool,
    ) -> Result<Saved, Error> {
        let _guard = self.lock()?;
        let saved = self.saved().await?;
        if saved.revision != revision {
            return Err(Error::Conflict);
        }
        if !authorized().await {
            return Err(Error::Unsafe);
        }
        self.publish(saved, preferences).await
    }

    fn store(&self) -> Result<Store, Error> {
        Store::new(&self.root, Product::Workboard, &self.instance)
    }

    pub(crate) async fn status(&self) -> Result<Status, Error> {
        self.store()?
            .status(&self.saved().await?.preferences.snapshot())
            .await
    }

    fn confirmation(&self, saved: Saved, plan: &Plan) -> Result<String, Error> {
        let bytes = serde_json::to_vec(&(
            "soulsteads-workboard-storage-review-v1",
            self.identity()?,
            saved.revision,
            &plan.confirmation,
        ))
        .map_err(|_| Error::Invalid)?;
        Ok(format!("{:x}", Sha256::digest(bytes)))
    }

    pub(crate) async fn preview(&self, intent: &Intent) -> Result<Plan, Error> {
        let saved = self.saved().await?;
        let mut plan = self
            .store()?
            .preview(&saved.preferences.snapshot(), intent)
            .await?;
        saved.preferences.edited(&plan.changes)?;
        if self.saved().await?.revision != saved.revision {
            return Err(Error::Conflict);
        }
        plan.confirmation = self.confirmation(saved, &plan)?;
        Ok(plan)
    }

    pub(crate) async fn apply(
        &self,
        intent: &Intent,
        review: &str,
        authorized: impl AsyncFnOnce() -> bool,
    ) -> Result<Status, Error> {
        let _guard = self.lock()?;
        let saved = self.saved().await?;
        let snapshot = saved.preferences.snapshot();
        let store = self.store()?;
        let plan = store.preview(&snapshot, intent).await?;
        if self.confirmation(saved, &plan)? != review {
            return Err(Error::Conflict);
        }
        let preferences = saved.preferences.edited(&plan.changes)?;
        if !authorized().await {
            return Err(Error::Unsafe);
        }
        store.commit(&snapshot, intent, &plan.confirmation).await?;
        let persisted = self
            .publish(saved, preferences)
            .await
            .map_err(|_| Error::Unconfirmed)?;
        store
            .status(&persisted.preferences.snapshot())
            .await
            .map_err(|_| Error::Unconfirmed)
    }
}

#[derive(ClapArgs)]
pub struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show saved workspace display preferences.
    Show,
    /// Set one or both local workspace display preferences.
    Set {
        #[arg(long, value_enum, required_unless_present = "expand_mobile_summary")]
        default_view: Option<View>,
        #[arg(long, value_name = "true|false")]
        expand_mobile_summary: Option<bool>,
    },
    /// Review where portable workspace preferences are stored.
    Storage(config_cli::StorageArgs),
}

pub async fn cli(board: &Path, args: Args) -> Result<(), Box<dyn std::error::Error>> {
    let installation = Installation::new(board).map_err(
        |_| "Use an initialized private Workboard database in an owner-only (0700) directory.",
    )?;
    match args.command {
        Command::Show => println!(
            "{}",
            serde_json::to_string_pretty(&installation.saved().await?)?
        ),
        Command::Set {
            default_view,
            expand_mobile_summary,
        } => {
            let saved = installation.saved().await?;
            let preferences = Preferences {
                default_view: default_view.unwrap_or(saved.preferences.default_view),
                expand_mobile_summary: expand_mobile_summary
                    .unwrap_or(saved.preferences.expand_mobile_summary),
            };
            let updated = installation
                .update(saved.revision, preferences, async || true)
                .await?;
            println!("{}", serde_json::to_string_pretty(&updated)?);
        }
        Command::Storage(args) => {
            let status = if let Some(intent) = args.request_for(Product::Workboard)? {
                let plan = installation.preview(&intent).await?;
                match args.decision(
                    &plan,
                    "Open a new Workboard tab to see the applied display defaults.",
                )? {
                    Decision::Report(report) => {
                        println!("{report}");
                        return Ok(());
                    }
                    Decision::Apply => {
                        installation
                            .apply(&intent, &plan.confirmation, async || true)
                            .await?
                    }
                }
            } else {
                installation.status().await?
            };
            if args.json {
                println!("{}", serde_json::to_string_pretty(&status)?);
            } else {
                println!("{}", config_cli::status_text(&status));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn display_prefs_and_storage_reviews_keep_independent_revisions() {
        let root = crate::test_support::private_dir();
        let board = tempfile::NamedTempFile::new_in(root.path()).unwrap();
        let installation = Installation::new(board.path()).unwrap();
        let local = Intent::Local {};
        let empty = installation.preview(&local).await.unwrap();
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);

        let changed = Preferences {
            default_view: View::Attention,
            expand_mobile_summary: true,
        };
        let saved = installation
            .update(0, changed, async || true)
            .await
            .unwrap();
        assert_eq!(saved.revision, 1);
        assert!(matches!(
            installation
                .apply(&local, &empty.confirmation, async || true)
                .await,
            Err(Error::Conflict)
        ));
        assert!(matches!(
            installation
                .update(1, Preferences::default(), async || false)
                .await,
            Err(Error::Unsafe)
        ));

        let current = installation.preview(&local).await.unwrap();
        let storage = installation
            .apply(&local, &current.confirmation, async || true)
            .await
            .unwrap();
        assert_eq!(storage.revision, 1);
        assert_eq!(installation.saved().await.unwrap().revision, 1);
        assert!(installation.saved().await.unwrap().preferences == changed);
        assert_eq!(board.as_file().metadata().unwrap().len(), 0);
    }
}
