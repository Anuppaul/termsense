use crate::diagnosis::dynamic_knowledge::CommandKnowledge;
use crate::diagnosis::dynamic_reason::{self, ErrorCategory, ErrorContext};
use crate::diagnosis::repair_local::filesystem::{ObservationError, ScopedPath};
use crate::diagnosis::repair_local::{
    explicitly_reads, input_operand, missing_path_message, mutating_words, native_messages,
    resource_report, safe_resource, FileFormat,
};
use crate::diagnosis::runtime_evidence::RuntimeEvidence;
use serde::Serialize;
use std::path::Path;

fn numeric_version(value: &str) -> Option<[u32; 3]> {
    let mut parts = value.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().map_or(Some(0), |part| part.parse().ok())?;
    parts.next().is_none().then_some([major, minor, patch])
}

fn minimum_version_check(
    category: ErrorCategory,
    messages: &[&str],
    knowledge: Option<&CommandKnowledge>,
) -> Option<(Outcome, String)> {
    if category != ErrorCategory::VersionIncompatible || messages.len() != 1 {
        return None;
    }
    let knowledge = knowledge?;
    knowledge.package.as_ref()?;
    let installed = knowledge.upstream_version.as_deref()?;
    // The native comparison must describe this packaged CLI's own version.
    // Dependency versions and pre-release syntax use different ordering rules.
    let (required, found) = messages[0]
        .strip_prefix("requires at least version ")?
        .split_once(", found ")?;
    if found != installed {
        return None;
    }
    let result = if numeric_version(found)? < numeric_version(required)? {
        Outcome::BelowMinimumVersion
    } else {
        Outcome::MeetsMinimumVersion
    };
    Some((result, format!("The native report names {found}; package metadata confirms it. Required minimum: {required}.")))
}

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
    RequiredVersion,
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
        Self::DependencyAvailability,
        Self::EnvironmentCompatibility,
        Self::ServiceAvailability,
        Self::PortAvailability,
        Self::RequiredVersion,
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
            Self::RequiredVersion => "Compare the installed release with the minimum version asserted by the native executable.",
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
    ModuleNotVisible,
    CompatibleProjectInterpreter,
    ServiceUnitMissing,
    EndpointRefused,
    EndpointNameUnresolved,
    EndpointTimedOut,
    BelowMinimumVersion,
    MeetsMinimumVersion,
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
    runtime: Option<&'a RuntimeEvidence>,
    finding: Option<dynamic_reason::NativeFinding>,
    version_comparison: Option<(Outcome, String)>,
}

impl<'a> Observer<'a> {
    pub(super) fn new(
        context: &'a ErrorContext,
        stderr: &str,
        knowledge: Option<&'a CommandKnowledge>,
        root: Option<&'a Path>,
        runtime: Option<&'a RuntimeEvidence>,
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
            runtime,
            finding: context.native_finding,
            version_comparison: minimum_version_check(category, &messages, knowledge),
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
                    || context.native_finding
                        == Some(dynamic_reason::NativeFinding::ExpectedDirectory)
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
                obs.access = access.as_deref().and_then(access_mode).or_else(|| {
                    if access.is_some()
                        && knowledge
                            .and_then(|known| {
                                crate::diagnosis::repair_local::documented_utility_input(
                                    context, resource, known,
                                )
                            })
                            .is_some()
                    {
                        Some(libc::R_OK)
                    } else {
                        None
                    }
                });
            }
            ErrorCategory::ResourceConflict => {
                obs.path_bound = resource_report(&messages, resource, |message| {
                    message.to_ascii_lowercase().ends_with("file exists")
                        || dynamic_reason::has_literal(message, "EEXIST")
                })
                .is_some();
            }
            ErrorCategory::ConfigurationInvalid => {
                obs.json_config_bound = resource_report(
                    &messages,
                    resource,
                    crate::diagnosis::repair_local::json_config_error,
                )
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

    pub(super) fn has_verified_runtime(&self) -> bool {
        self.runtime.is_some_and(|data| data.repair.is_some())
    }

    pub(super) fn expects_directory(&self) -> bool {
        self.finding == Some(dynamic_reason::NativeFinding::ExpectedDirectory)
    }

    pub(super) fn endpoint_failure(&self) -> Option<Outcome> {
        use dynamic_reason::NativeFinding;
        match self.finding {
            Some(NativeFinding::EndpointRefused) => Some(Outcome::EndpointRefused),
            Some(NativeFinding::EndpointNameUnresolved) => Some(Outcome::EndpointNameUnresolved),
            Some(NativeFinding::EndpointTimedOut) => Some(Outcome::EndpointTimedOut),
            _ => None,
        }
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
            Check::DependencyAvailability => self.runtime.is_some(),
            Check::EnvironmentCompatibility => self.has_verified_runtime(),
            Check::ServiceAvailability => {
                self.finding == Some(dynamic_reason::NativeFinding::ServiceUnitMissing)
            }
            Check::PortAvailability => self.endpoint_failure().is_some(),
            Check::RequiredVersion => self.version_comparison.is_some(),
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
            Check::ServiceAvailability => (
                Authority::CapturedInvocation,
                Outcome::ServiceUnitMissing,
                None,
            ),
            Check::PortAvailability => (
                Authority::CapturedInvocation,
                self.endpoint_failure().unwrap_or(Outcome::Unavailable),
                None,
            ),
            Check::RequiredVersion => {
                let (result, evidence) = self
                    .version_comparison
                    .as_ref()
                    .map_or((Outcome::Unavailable, None), |(outcome, text)| {
                        (*outcome, Some(text.clone()))
                    });
                (Authority::InstalledCommandMetadata, result, evidence)
            }
            Check::DependencyAvailability => (
                Authority::CapturedInvocation,
                Outcome::ModuleNotVisible,
                self.runtime.map(|data| data.module.clone()),
            ),
            Check::EnvironmentCompatibility => (
                Authority::ScopedFilesystem,
                Outcome::CompatibleProjectInterpreter,
                self.runtime
                    .and_then(|data| data.repair.as_ref())
                    .map(|repair| repair.interpreter.clone()),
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
