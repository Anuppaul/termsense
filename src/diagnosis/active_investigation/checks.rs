use crate::diagnosis::dynamic_knowledge::CommandKnowledge;
use crate::diagnosis::dynamic_reason::{self, ErrorCategory, ErrorContext};
use crate::diagnosis::repair_local::filesystem::{ObservationError, ScopedPath};
use crate::diagnosis::repair_local::{
    explicitly_reads, input_operand, missing_path_message, mutating_words, native_messages,
    resource_report, safe_resource, FileFormat,
};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Check {
    NativeInvocation,
    FilesystemExistence,
    ResourceType,
    DirectoryTraversal,
    FileFormat,
    EffectivePermissions,
    StorageAvailability,
    ExecutableResolution,
    PackageOwnership,
    PackageInstallation,
    InstalledVersion,
    DependencyAvailability,
    JsonConfigurationSyntax,
    ConfigurationValidity,
    ServiceAvailability,
    PortAvailability,
    EnvironmentCompatibility,
    RuntimeInputValidity,
    StorageQuota,
}

impl Check {
    pub(super) const ORDER: &[Self] = &[
        Self::NativeInvocation,
        Self::FilesystemExistence,
        Self::ResourceType,
        Self::DirectoryTraversal,
        Self::FileFormat,
        Self::EffectivePermissions,
        Self::StorageAvailability,
        Self::ExecutableResolution,
        Self::PackageOwnership,
        Self::PackageInstallation,
        Self::InstalledVersion,
        Self::JsonConfigurationSyntax,
    ];

    pub(super) fn is_filesystem(self) -> bool {
        matches!(
            self,
            Self::FilesystemExistence
                | Self::ResourceType
                | Self::DirectoryTraversal
                | Self::FileFormat
                | Self::EffectivePermissions
                | Self::StorageAvailability
                | Self::JsonConfigurationSyntax
        )
    }

    pub(super) fn instruction(self) -> &'static str {
        match self {
            Self::NativeInvocation => "Confirm the exact option or subcommand rejected by the native parser.",
            Self::FilesystemExistence => "Verify the exact entry in the original working directory or mount namespace.",
            Self::ResourceType => "Compare the actual entry type with the type required by the operation.",
            Self::DirectoryTraversal => "Check the parent chain and search permission for the original runtime identity.",
            Self::FileFormat => "Identify the input format and compare it with the format required by the original command mode.",
            Self::EffectivePermissions => "Check the exact requested access mode under the identity that ran the command.",
            Self::StorageAvailability => "Check available blocks and inodes on the filesystem used by the original command.",
            Self::ExecutableResolution => "Identify which executable the original shell or launcher resolves.",
            Self::PackageOwnership => "Identify the owner of the exact executable in the local package database.",
            Self::PackageInstallation => "Confirm that the relevant package is installed in the original runtime.",
            Self::InstalledVersion => "Identify the installed release and compare it with the applicable supported versions.",
            Self::DependencyAvailability => "Identify the exact required dependency and check its availability in the original runtime.",
            Self::JsonConfigurationSyntax => {
                "Validate the explicitly identified configuration with a strict JSON parser."
            }
            Self::ConfigurationValidity => "Check the reported entry against the installed version's schema and effective configuration.",
            Self::ServiceAvailability => "Identify the expected service using existing status and startup records.",
            Self::PortAvailability => "Verify the intended listener, endpoint, and network namespace from existing configuration or status records.",
            Self::EnvironmentCompatibility => "Compare the operation's prerequisites with the original runtime and confirm any required variables without exposing their values.",
            Self::RuntimeInputValidity => "Validate the intended input with a trusted read-only validator for that format.",
            Self::StorageQuota => "Check filesystem quotas and process limits under the identity that ran the original command.",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Authority {
    CapturedInvocation,
    InstalledCommandMetadata,
    ScopedFilesystem,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Outcome {
    InvocationRejected,
    Present,
    Absent,
    NonDirectoryComponent,
    Directory,
    RegularFile,
    OtherResource,
    Traversable,
    TraversalDenied,
    AccessAllowed,
    AccessDenied,
    FileFormat {
        actual: FileFormat,
        required: FileFormat,
    },
    Capacity {
        available_bytes: u64,
        available_inodes: Option<u64>,
    },
    ResolvedExecutable,
    OwningPackage,
    InstalledPackage,
    InstalledVersion,
    InvalidJson,
    ValidJson,
    Unavailable,
    ScopeRejected,
}

#[derive(Debug, Serialize)]
pub(super) struct Observation {
    pub(super) check: Check,
    pub(super) authority: Authority,
    pub(super) result: Outcome,
    evidence: Option<String>,
}

pub(super) struct Observer<'a> {
    category: ErrorCategory,
    resource: Option<&'a str>,
    root: Option<&'a Path>,
    knowledge: Option<&'a CommandKnowledge>,
    scoped: Option<Result<ScopedPath, ObservationError>>,
    path_bound: bool,
    format: Option<FileFormat>,
    access: Option<i32>,
    storage_bound: bool,
    json_config_bound: bool,
    invocation_bound: bool,
}

impl<'a> Observer<'a> {
    pub(super) fn new(
        context: &'a ErrorContext,
        stderr: &str,
        knowledge: Option<&'a CommandKnowledge>,
        root: Option<&'a Path>,
    ) -> Self {
        let messages = native_messages(context, stderr);
        let mut resource = context
            .resource
            .as_deref()
            .filter(|name| safe_resource(name));
        let mut category = context.category;
        if resource.is_none()
            && matches!(
                category,
                ErrorCategory::Unknown | ErrorCategory::InvalidInput
            )
            && context.argv.len() <= 64
            && messages
                .iter()
                .any(|message| FileFormat::expected(message).is_some())
        {
            let mut operands = context.argv.iter().filter(|operand| {
                safe_resource(operand)
                    && resource_report(&messages, operand, is_format_diagnostic).is_some()
            });
            resource = operands
                .next()
                .filter(|_| operands.next().is_none())
                .map(String::as_str);
            if resource.is_some() {
                category = ErrorCategory::InvalidInput;
            }
        }

        let mut obs = Self {
            category,
            resource,
            root,
            knowledge: knowledge.filter(|known| known.requested == context.executable),
            scoped: None,
            path_bound: false,
            format: None,
            access: None,
            storage_bound: false,
            json_config_bound: false,
            invocation_bound: context.parser_signature.is_some()
                && context.rejected_argument.is_some(),
        };
        let Some(resource) = resource.filter(|_| (1..128).contains(&context.status)) else {
            return obs;
        };
        if context.argv.len() > 64
            || context
                .argv
                .iter()
                .filter(|word| word.as_str() == resource)
                .count()
                != 1
        {
            return obs;
        }
        match category {
            ErrorCategory::MissingResource => {
                obs.path_bound = resource_report(&messages, resource, |message| {
                    missing_path_message(message)
                        || message.to_ascii_lowercase().ends_with("not a directory")
                        || dynamic_reason::has_literal(message, "ENOTDIR")
                })
                .is_some();
            }
            ErrorCategory::InvalidInput => {
                obs.format = resource_report(&messages, resource, is_format_diagnostic)
                    .and_then(|message| FileFormat::expected(&message))
                    .filter(|_| input_operand(context, resource, knowledge).is_some());
                obs.path_bound = obs.format.is_some()
                    || resource_report(&messages, resource, |message| {
                        message.to_ascii_lowercase().ends_with("is a directory")
                            || dynamic_reason::has_literal(message, "EISDIR")
                    })
                    .is_some();
            }
            ErrorCategory::PermissionDenied => {
                let access = resource_report(&messages, resource, |message| {
                    message.to_ascii_lowercase().ends_with("permission denied")
                        || dynamic_reason::has_literal(message, "EACCES")
                });
                obs.path_bound = access.is_some();
                obs.access = access.as_deref().and_then(access_mode);
            }
            ErrorCategory::ResourceConflict => {
                obs.path_bound = resource_report(&messages, resource, |message| {
                    message.to_ascii_lowercase().ends_with("file exists")
                        || dynamic_reason::has_literal(message, "EEXIST")
                })
                .is_some();
            }
            ErrorCategory::ConfigurationInvalid => {
                obs.json_config_bound = resource_report(&messages, resource, |message| {
                    let lower = message.to_ascii_lowercase();
                    dynamic_reason::has_literal(&lower, "json")
                        && (lower.contains("configuration") || lower.contains("config file"))
                        && ["parse", "syntax", "malformed", "invalid json"]
                            .iter()
                            .any(|marker| lower.contains(marker))
                })
                .is_some();
                obs.path_bound = obs.json_config_bound;
            }
            ErrorCategory::ResourceExhausted => {
                obs.storage_bound = resource_report(&messages, resource, |message| {
                    message
                        .to_ascii_lowercase()
                        .ends_with("no space left on device")
                        || dynamic_reason::has_literal(message, "ENOSPC")
                })
                .is_some();
                obs.path_bound = obs.storage_bound;
            }
            _ => {}
        }
        obs
    }

    pub(super) fn category(&self) -> ErrorCategory {
        self.category
    }

    pub(super) fn resource(&self) -> Option<&'a str> {
        self.resource
    }

    pub(super) fn has_filesystem_scope(&self) -> bool {
        self.root.is_some()
    }

    pub(super) fn can_attempt(&self, check: Check) -> bool {
        if check.is_filesystem() && !(self.root.is_some() && self.path_bound) {
            return false;
        }
        match check {
            Check::NativeInvocation => self.invocation_bound,
            Check::FileFormat => self.format.is_some(),
            Check::EffectivePermissions => self.access.is_some(),
            Check::StorageAvailability => self.storage_bound,
            Check::JsonConfigurationSyntax => self.json_config_bound,
            Check::ExecutableResolution => self.knowledge.is_some(),
            Check::PackageOwnership | Check::PackageInstallation => {
                self.knowledge.is_some_and(|known| known.package.is_some())
            }
            Check::InstalledVersion => self.knowledge.is_some_and(|known| known.version.is_some()),
            _ => Check::ORDER.contains(&check),
        }
    }

    pub(super) fn observe(&mut self, check: Check) -> Observation {
        let (authority, result, evidence) = match check {
            Check::NativeInvocation => (
                Authority::CapturedInvocation,
                Outcome::InvocationRejected,
                None,
            ),
            Check::ExecutableResolution => (
                Authority::InstalledCommandMetadata,
                Outcome::ResolvedExecutable,
                self.knowledge.map(|known| {
                    crate::diagnosis::evidence_text::clean(
                        &known.executable.to_string_lossy(),
                        512,
                        false,
                    )
                }),
            ),
            Check::PackageOwnership | Check::PackageInstallation | Check::InstalledVersion => {
                let (result, evidence) = match check {
                    Check::PackageOwnership => (
                        Outcome::OwningPackage,
                        self.knowledge.and_then(|known| known.package.clone()),
                    ),
                    Check::PackageInstallation => (
                        Outcome::InstalledPackage,
                        self.knowledge.and_then(|known| known.package.clone()),
                    ),
                    _ => (
                        Outcome::InstalledVersion,
                        self.knowledge.and_then(|known| known.version.clone()),
                    ),
                };
                (Authority::InstalledCommandMetadata, result, evidence)
            }
            _ => (
                Authority::ScopedFilesystem,
                self.observe_filesystem(check),
                None,
            ),
        };
        Observation {
            check,
            authority,
            result,
            evidence,
        }
    }

    fn observe_filesystem(&mut self, check: Check) -> Outcome {
        let Some((root, operand)) = self.root.zip(self.resource) else {
            return Outcome::ScopeRejected;
        };
        let path = self
            .scoped
            .get_or_insert_with(|| ScopedPath::open(root, Path::new(operand)));
        let path = match path {
            Ok(path) => path,
            Err(error) => return failure(*error),
        };
        let result =
            match check {
                Check::FilesystemExistence => path.metadata().map(|_| Outcome::Present),
                Check::ResourceType => path.metadata().map(|metadata| {
                    if metadata.is_file() {
                        Outcome::RegularFile
                    } else if metadata.is_dir() {
                        Outcome::Directory
                    } else {
                        Outcome::OtherResource
                    }
                }),
                Check::DirectoryTraversal => path
                    .parent_path()
                    .and_then(|parent| {
                        // A traversal check must consult the parent's type. On an
                        // ordinary file X_OK tests executable permission, not traversal.
                        if !parent.metadata()?.is_dir() {
                            return Err(ObservationError::NotDirectory);
                        }
                        parent.effective_access(libc::X_OK)
                    })
                    .map(|allowed| {
                        if allowed {
                            Outcome::Traversable
                        } else {
                            Outcome::TraversalDenied
                        }
                    }),
                Check::EffectivePermissions => path
                    .effective_access(self.access.expect("checked access mode"))
                    .map(|allowed| {
                        if allowed {
                            Outcome::AccessAllowed
                        } else {
                            Outcome::AccessDenied
                        }
                    }),
                Check::FileFormat => path.read_header().map(|(bytes, length)| {
                    match FileFormat::detect(&bytes[..length]) {
                        Some(actual) => Outcome::FileFormat {
                            actual,
                            required: self.format.expect("checked native file format"),
                        },
                        None => Outcome::Unavailable,
                    }
                }),
                Check::JsonConfigurationSyntax => path.read_small_file().map(|(bytes, length)| {
                    match serde_json::from_slice::<serde_json::Value>(&bytes[..length]) {
                        Ok(_) => Outcome::ValidJson,
                        Err(error) if error.is_eof() => Outcome::InvalidJson,
                        Err(error) if error.is_syntax() => {
                            let message = error.to_string();
                            if message.starts_with("recursion limit exceeded")
                                || message.starts_with("number out of range")
                            {
                                Outcome::Unavailable
                            } else {
                                Outcome::InvalidJson
                            }
                        }
                        Err(_) => Outcome::Unavailable,
                    }
                }),
                Check::StorageAvailability => {
                    path.capacity_observation()
                        .map(|(available_bytes, available_inodes)| Outcome::Capacity {
                            available_bytes,
                            available_inodes,
                        })
                }
                _ => return Outcome::Unavailable,
            };
        match result {
            Err(ObservationError::Permission) if check == Check::DirectoryTraversal => {
                Outcome::TraversalDenied
            }
            result => result.unwrap_or_else(failure),
        }
    }
}

fn is_format_diagnostic(message: &str) -> bool {
    !mutating_words(message) && FileFormat::expected(message).is_some()
}

fn access_mode(message: &str) -> Option<i32> {
    let lower = message.to_ascii_lowercase();
    let write = lower.contains("for writing") || lower.contains("cannot write ");
    let read = explicitly_reads(message);
    match (read, write) {
        (true, false) => Some(libc::R_OK),
        (false, true) => Some(libc::W_OK),
        _ => None,
    }
}

fn failure(error: ObservationError) -> Outcome {
    match error {
        ObservationError::Missing => Outcome::Absent,
        ObservationError::NotDirectory => Outcome::NonDirectoryComponent,
        ObservationError::Unauthorized => Outcome::ScopeRejected,
        _ => Outcome::Unavailable,
    }
}
