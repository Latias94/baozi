//! Arguments for editing, querying, and delivering session revisions.

mod options;

use std::path::PathBuf;

use baozi::session::{CheckoutRecipeFormat, ExpectedHead};
use clap::{ArgGroup, Args, Subcommand, ValueEnum};

use super::{
    ExportFormatArg, GltfStrictPresetArg, VisualModeArg, VisualProfileArg, VisualViewArg,
    nonnegative_tolerance,
};
pub(crate) use options::{DeliveryArgs, InspectContactArgs, OutputsArgs, PoseArgs, VerifyArgs};

#[derive(Args)]
pub(crate) struct SessionArgs {
    #[command(subcommand)]
    pub(crate) command: SessionCommand,
}

#[derive(Subcommand)]
pub(crate) enum SessionCommand {
    /// Initialize an empty session directory.
    Init {
        #[arg(value_name = "DIR")]
        directory: PathBuf,
        /// Write a JSON receipt to stdout.
        #[arg(long)]
        json: bool,
    },
    /// Show the current head, checkpoint count, and undo availability.
    Status(SessionPath),
    /// Page through physical commits, newest first.
    Log(LogArgs),
    /// Import a Recipe v1 file as a verified session commit.
    Apply(Box<ApplyArgs>),
    /// Apply an atomic edit batch and verify the resulting scene.
    Edit(Box<EditArgs>),
    /// Export a recipe revision for use outside the session.
    Checkout(CheckoutArgs),
    /// Create, list, or delete named history checkpoints.
    Checkpoint(CheckpointArgs),
    /// Restore the next state on the session's undo chain as a new commit.
    Undo(UndoArgs),
    /// Restore a specific history state as a new commit.
    Rollback(RollbackArgs),
    /// Inspect committed recipe definitions and optional scene details.
    Inspect(SessionInspectArgs),
    /// Audit a committed recipe using its captured assets.
    Lint(SessionLintArgs),
    /// Compare recipes, compiled scenes, or rendered surfaces. Differences return status 3.
    Diff(SessionDiffArgs),
    /// Build and optionally deliver exports and previews from a committed recipe.
    Build(Box<SessionBuildArgs>),
    /// Deliver retained artifacts without recompiling the recipe.
    Materialize(MaterializeArgs),
    /// Validate the session and remove abandoned staging files.
    Recover {
        #[command(flatten)]
        path: SessionPath,
        /// Rotate the store instance ID while retaining reachable history.
        #[arg(long)]
        recreate: bool,
    },
    /// Sweep unreachable objects and abandoned staging files.
    Gc(SessionPath),
}

impl SessionCommand {
    pub(super) fn check_flags(&self) -> Result<(), &'static str> {
        match self {
            Self::Apply(args) => args.edit.check_flags(),
            Self::Edit(args) => args.edit.check_flags(),
            Self::Inspect(args) => args.contacts.check_flags(args.show_contacts),
            Self::Lint(args) => args.verify.check_flags(false),
            Self::Diff(args)
                if args.visual_out.is_some() && args.visual_size.unwrap_or(512) > 682 =>
            {
                Err("--visual-out requires --visual-size of at most 682 pixels")
            }
            Self::Build(args) => {
                args.outputs.check_flags()?;
                args.verify.check_flags(args.outputs.contact_preview())
            }
            _ => Ok(()),
        }
    }

    pub(super) fn is_json(&self) -> bool {
        match self {
            Self::Init { json, .. } => *json,
            Self::Status(path) | Self::Recover { path, .. } | Self::Gc(path) => path.json,
            Self::Log(args) => args.path.json,
            Self::Apply(args) => args.edit.path.json,
            Self::Edit(args) => args.edit.path.json,
            Self::Checkout(args) => args.path.json,
            Self::Checkpoint(args) => args.path.json,
            Self::Undo(args) => args.path.json,
            Self::Rollback(args) => args.undo.path.json,
            Self::Inspect(args) => args.path.json,
            Self::Lint(args) => args.path.json,
            Self::Diff(args) => args.path.json,
            Self::Build(args) => args.path.json,
            Self::Materialize(args) => args.path.json,
        }
    }
}

#[derive(Args)]
pub(crate) struct SessionPath {
    /// Directory containing the session store.
    #[arg(long, value_name = "DIR")]
    pub(crate) session: PathBuf,
    /// Write one JSON object to stdout.
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Args)]
pub(crate) struct LogArgs {
    #[command(flatten)]
    pub(crate) path: SessionPath,
    /// Maximum number of commits in this page.
    #[arg(long, default_value = "32", value_parser = clap::value_parser!(u16).range(1..=1024))]
    pub(crate) limit: u16,
    /// Start strictly before this sequence. Use the previous page's next_before value.
    #[arg(long, value_name = "SEQ")]
    pub(crate) cursor: Option<u64>,
}

#[derive(Args)]
pub(crate) struct MutationArgs {
    /// Match the store generation, sequence, and recipe revision from a receipt.
    #[arg(
        long,
        value_name = "INSTANCE:SEQ:REV|none",
        conflicts_with = "force_latest"
    )]
    pub(crate) expected_head: Option<ExpectedHead>,
    /// Use the latest head as the compare-and-swap baseline (default).
    #[arg(long)]
    pub(crate) force_latest: bool,
    /// Idempotency key. Omit to generate a new key for this invocation.
    #[arg(long, value_name = "ID", value_parser = request_id)]
    pub(crate) request_id: Option<String>,
}

fn request_id(id: &str) -> Result<String, &'static str> {
    if id.is_empty() || id.len() > 256 {
        return Err("request ID must contain 1 to 256 bytes");
    }
    Ok(id.to_owned())
}

#[derive(Args)]
pub(crate) struct EditOptions {
    #[command(flatten)]
    pub(crate) path: SessionPath,
    #[command(flatten)]
    pub(crate) mutation: MutationArgs,
    /// Record a message with the edit commit.
    #[arg(long, value_name = "MSG")]
    pub(crate) message: Option<String>,
    /// Ingest or refresh assets from this directory.
    #[arg(long, value_name = "DIR")]
    pub(crate) asset_root: Option<PathBuf>,
    /// Verify a fresh asset capture against this lock manifest.
    #[arg(long, value_name = "PATH")]
    pub(crate) asset_lock: Option<PathBuf>,
    /// Request lint verification explicitly. Edits always run verification.
    #[arg(long = "lint")]
    pub(crate) _lint: bool,
    /// Condition the scene for this engine before verifying and building outputs.
    #[arg(long, value_enum)]
    pub(crate) target: Option<super::EngineTarget>,
    #[command(flatten)]
    pub(crate) verify: VerifyArgs,
    /// Numeric preset for glTF imports. Requires --strict or an inherited strict import policy.
    #[arg(long, value_enum, conflicts_with = "no_strict")]
    pub(crate) gltf_strict_preset: Option<GltfStrictPresetArg>,
    #[command(flatten)]
    pub(crate) outputs: OutputsArgs,
}

impl EditOptions {
    pub(super) fn check_flags(&self) -> Result<(), &'static str> {
        self.outputs.check_flags()?;
        self.verify.check_flags(self.outputs.contact_preview())
    }
}

#[derive(Args)]
#[command(group(ArgGroup::new("operations").required(true).args(["ops_file", "ops_json", "set"])))]
pub(crate) struct EditArgs {
    #[command(flatten)]
    pub(crate) edit: EditOptions,
    /// Read a JSON array of edit operations. Use - to read stdin.
    #[arg(long, value_name = "FILE|-")]
    pub(crate) ops_file: Option<PathBuf>,
    /// Read a JSON array of edit operations from the argument.
    #[arg(long, value_name = "JSON")]
    pub(crate) ops_json: Option<String>,
    /// Set defs.NAME.FIELD, defs.NAME./POINTER, or param.NAME. End an array pointer in /+ to append a JSON value. Repeat to apply in order.
    #[arg(long, value_name = "TARGET=VALUE", value_parser = assignment)]
    pub(crate) set: Vec<String>,
}

#[derive(Args)]
pub(crate) struct ApplyArgs {
    /// Recipe v1 JSON or bzi 1 text file (.bzi or .json).
    #[arg(value_name = "RECIPE")]
    pub(crate) recipe: PathBuf,
    /// Override a declared recipe parameter. Repeat once for each key.
    #[arg(short = 'P', long = "param", value_name = "KEY=VALUE", value_parser = assignment)]
    pub(crate) params: Vec<String>,
    /// Initialize the session directory when it is missing or empty.
    #[arg(long)]
    pub(crate) init: bool,
    /// Refresh captured assets even when the previous revision locked them.
    #[arg(long)]
    pub(crate) refresh_assets: bool,
    #[command(flatten)]
    pub(crate) edit: EditOptions,
}

fn assignment(input: &str) -> Result<String, &'static str> {
    if input
        .split_once('=')
        .is_some_and(|(target, _)| !target.is_empty())
    {
        Ok(input.to_owned())
    } else {
        Err("expected a nonempty target followed by =VALUE")
    }
}

#[derive(Args)]
pub(crate) struct CheckoutArgs {
    #[command(flatten)]
    pub(crate) path: SessionPath,
    /// Commit sequence, commit ID, checkpoint name, head, or genesis.
    #[arg(long, value_name = "REV")]
    pub(crate) at: Option<String>,
    /// Write the recipe to this path.
    #[arg(short, long, value_name = "PATH")]
    pub(crate) out: PathBuf,
    /// Also write the revision's asset lock.
    #[arg(long, value_name = "PATH")]
    pub(crate) lock_out: Option<PathBuf>,
    /// Export the attached template and parameter overrides.
    #[arg(long)]
    pub(crate) template: bool,
    /// Encoding for the recipe or attached template.
    #[arg(long, value_enum, default_value_t = CheckoutFormatArg::Json)]
    pub(crate) format: CheckoutFormatArg,
    /// Permit replacement of differing output files.
    #[arg(long)]
    pub(crate) overwrite: bool,
    /// Prepare and check the output paths without writing files.
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum CheckoutFormatArg {
    Json,
    Bzi,
}

impl From<CheckoutFormatArg> for CheckoutRecipeFormat {
    fn from(format: CheckoutFormatArg) -> Self {
        match format {
            CheckoutFormatArg::Json => Self::Json,
            CheckoutFormatArg::Bzi => Self::Bzi,
        }
    }
}

#[derive(Args)]
#[command(group(ArgGroup::new("checkpoint_action").required(true).args(["name", "list", "delete"])))]
pub(crate) struct CheckpointArgs {
    #[command(flatten)]
    pub(crate) path: SessionPath,
    #[command(flatten)]
    pub(crate) mutation: MutationArgs,
    /// Name of the checkpoint to create.
    #[arg(value_name = "NAME")]
    pub(crate) name: Option<String>,
    /// Describe the checkpoint.
    #[arg(long, value_name = "TEXT", requires = "name")]
    pub(crate) note: Option<String>,
    /// Replace the checkpoint if the name already exists.
    #[arg(long, requires = "name")]
    pub(crate) overwrite: bool,
    /// List named checkpoints.
    #[arg(long, conflicts_with_all = ["expected_head", "force_latest", "request_id"])]
    pub(crate) list: bool,
    /// Delete a named checkpoint.
    #[arg(long, value_name = "NAME")]
    pub(crate) delete: Option<String>,
}

#[derive(Args)]
pub(crate) struct UndoArgs {
    #[command(flatten)]
    pub(crate) path: SessionPath,
    #[command(flatten)]
    pub(crate) mutation: MutationArgs,
    /// Record a message with the history commit.
    #[arg(long, value_name = "MSG")]
    pub(crate) message: Option<String>,
}

#[derive(Args)]
#[command(group(ArgGroup::new("rollback_target").required(true).args(["checkpoint", "commit", "genesis"])))]
pub(crate) struct RollbackArgs {
    #[command(flatten)]
    pub(crate) undo: UndoArgs,
    /// Restore the revision saved under this name.
    #[arg(long, value_name = "NAME")]
    pub(crate) checkpoint: Option<String>,
    /// Restore the revision at this sequence or commit ID.
    #[arg(long, alias = "to", value_name = "SEQ|ID")]
    pub(crate) commit: Option<String>,
    /// Restore the empty session state.
    #[arg(long)]
    pub(crate) genesis: bool,
}

#[derive(Args)]
pub(crate) struct McpArgs {
    /// Session store to serve for the lifetime of this process.
    #[arg(long, value_name = "DIR")]
    pub(crate) session: PathBuf,
    /// Initialize the session directory when it is missing or empty.
    #[arg(long)]
    pub(crate) init: bool,
    /// Open the store with shared, read-only handles and disallow mutations.
    #[arg(long)]
    pub(crate) read_only: bool,
    /// Bind and synchronize a disk BZI entry and its local modules.
    #[arg(long, value_name = "FILE")]
    pub(crate) recipe: Option<PathBuf>,
    /// Permit native asset reads beneath this directory.
    #[arg(long, value_name = "DIR")]
    pub(crate) asset_root: Option<PathBuf>,
    /// Permit native output writes beneath this directory.
    #[arg(long, value_name = "DIR")]
    pub(crate) export_root: Option<PathBuf>,
    /// Maximum bytes in an incoming JSON-RPC line, excluding its newline [default: 16777216].
    #[arg(long, value_name = "BYTES", value_parser = positive_bytes)]
    pub(crate) max_message_bytes: Option<usize>,
    /// Cooperative cancellation deadline (ms) to finish accepted work and flush stdout after stdin closes.
    #[arg(long, value_name = "MS", default_value_t = 8000)]
    pub(crate) drain_timeout_ms: u64,
}

fn positive_bytes(input: &str) -> Result<usize, &'static str> {
    input
        .parse::<usize>()
        .ok()
        .filter(|&n| n > 0)
        .ok_or("expected a positive byte count")
}

#[derive(Args)]
pub(crate) struct SessionInspectArgs {
    #[command(flatten)]
    pub(crate) path: SessionPath,
    /// Commit sequence, commit ID, checkpoint name, head, or genesis.
    #[arg(long, value_name = "REV")]
    pub(crate) at: Option<String>,
    /// Inspect the named recipe definition.
    #[arg(long, value_name = "NAME")]
    pub(crate) part: Option<String>,
    /// Include physical contact findings.
    #[arg(long = "contacts")]
    pub(crate) show_contacts: bool,
    /// Include mesh quality and topology for the compiled scene.
    #[arg(long)]
    pub(crate) topology: bool,
    /// Include authored socket definitions.
    #[arg(long)]
    pub(crate) sockets: bool,
    /// Include the compiled scene's node hierarchy.
    #[arg(long)]
    pub(crate) tree: bool,
    #[command(flatten)]
    pub(crate) pose: PoseArgs,
    #[command(flatten)]
    pub(crate) contacts: InspectContactArgs,
}

#[derive(Args)]
pub(crate) struct SessionLintArgs {
    #[command(flatten)]
    pub(crate) path: SessionPath,
    /// Commit sequence, commit ID, checkpoint name, head, or genesis.
    #[arg(long, value_name = "REV")]
    pub(crate) at: Option<String>,
    /// Use the engine's delivery profile and audit thresholds.
    #[arg(long, value_enum)]
    pub(crate) target: Option<super::EngineTarget>,
    /// Include an in-memory export in the audit.
    #[arg(long, value_enum)]
    pub(crate) for_export: Option<ExportFormatArg>,
    /// Override the recommended maximum texture dimension.
    #[arg(long, value_name = "PX", value_parser = clap::value_parser!(u32).range(1..))]
    pub(crate) max_texture_size: Option<u32>,
    #[command(flatten)]
    pub(crate) verify: VerifyArgs,
}

#[derive(Args)]
#[command(group(ArgGroup::new("session_visual").args(["visual", "visual_only"])))]
pub(crate) struct SessionDiffArgs {
    #[command(flatten)]
    pub(crate) path: SessionPath,
    /// Baseline commit sequence, commit ID, checkpoint name, head, or genesis.
    #[arg(long, value_name = "REV")]
    pub(crate) from: String,
    /// Candidate commit sequence, commit ID, checkpoint name, head, or genesis.
    #[arg(long, value_name = "REV")]
    pub(crate) to: String,
    /// Compare compiled scene structure and geometry.
    #[arg(long, conflicts_with = "visual_only")]
    pub(crate) scene: bool,
    /// Include a visual comparison in addition to the primary comparison.
    #[arg(long)]
    pub(crate) visual: bool,
    /// Compare rendered surfaces only.
    #[arg(long)]
    pub(crate) visual_only: bool,
    /// Surface data to compare [default: albedo].
    #[arg(long, value_enum, requires = "session_visual")]
    pub(crate) visual_mode: Option<VisualModeArg>,
    /// Render one view or a quad [default: quad].
    #[arg(long, value_enum, requires = "session_visual")]
    pub(crate) visual_view: Option<VisualViewArg>,
    /// Comparison layout edge length in pixels [default: 512].
    #[arg(long, value_name = "PX", value_parser = clap::value_parser!(u32).range(2..=2048), requires = "session_visual")]
    pub(crate) visual_size: Option<u32>,
    /// Visual comparison thresholds [default: strict].
    #[arg(long, value_enum, requires = "session_visual")]
    pub(crate) visual_profile: Option<VisualProfileArg>,
    /// Write a baseline, candidate, and difference PNG.
    #[arg(long, value_name = "PATH", requires = "session_visual")]
    pub(crate) visual_out: Option<PathBuf>,
    /// Permit replacement of a differing heatmap.
    #[arg(long, requires = "visual_out")]
    pub(crate) overwrite: bool,
    #[command(flatten)]
    pub(crate) pose: PoseArgs,
    /// Absolute numeric tolerance for compiled geometry.
    #[arg(long, default_value_t = 1e-5, value_parser = nonnegative_tolerance)]
    pub(crate) tolerance: f32,
}

impl SessionDiffArgs {
    pub(crate) fn compares_scene(&self) -> bool {
        self.scene || self.pose.pose_at.is_some() && !self.visual_only
    }
}

#[derive(Args)]
#[command(mut_arg("check_contacts", |arg| arg.visible_alias("contacts").long_help(
    "Audit physical contact, penetration, and clearance between visible bodies. Also available as --contacts."
)))]
pub(crate) struct SessionBuildArgs {
    #[command(flatten)]
    pub(crate) path: SessionPath,
    /// Commit sequence, commit ID, checkpoint name, head, or genesis.
    #[arg(long, value_name = "REV")]
    pub(crate) at: Option<String>,
    /// Audit the compiled scene before preparing deliverables.
    #[arg(long)]
    pub(crate) lint: bool,
    #[command(flatten)]
    pub(crate) verify: VerifyArgs,
    #[command(flatten)]
    pub(crate) delivery: DeliveryArgs,
    #[command(flatten)]
    pub(crate) outputs: OutputsArgs,
}

#[derive(Args)]
#[command(group(ArgGroup::new("artifact_selection").required(true).args(["artifact", "all_to"])))]
pub(crate) struct MaterializeArgs {
    #[command(flatten)]
    pub(crate) path: SessionPath,
    /// Commit sequence, commit ID, checkpoint name, head, or genesis.
    #[arg(long, value_name = "REV")]
    pub(crate) at: Option<String>,
    /// Deliver the artifact with this ID.
    #[arg(long, value_name = "ID", requires = "out")]
    pub(crate) artifact: Option<String>,
    /// Destination for the selected artifact.
    #[arg(long, value_name = "PATH", requires = "artifact")]
    pub(crate) out: Option<PathBuf>,
    /// Deliver all artifacts of the selected commit under this directory.
    #[arg(long, value_name = "DIR")]
    pub(crate) all_to: Option<PathBuf>,
    /// Permit replacement of differing output files.
    #[arg(long)]
    pub(crate) overwrite: bool,
}
