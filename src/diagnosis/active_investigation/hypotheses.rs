use super::checks::{Check, Observation, Observer, Outcome};
use crate::diagnosis::dynamic_reason::ErrorCategory;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::diagnosis) enum Cause {
    InvocationRejected,
    MissingEntry,
    MissingParent,
    NonDirectoryComponent,
    UnexpectedDirectory,
    UnexpectedFile,
    IncompatibleFormat,
    InvalidContent,
    TargetAccessDenied,
    DirectoryTraversalDenied,
    AccessPolicyOrRuntimeIdentity,
    MissingDependency,
    DependencyNotVisible,
    DependencyOutsideRuntime,
    UnsupportedVersion,
    RuntimeMismatch,
    InvalidJsonConfiguration,
    InvalidConfiguration,
    IncorrectConfigurationSelected,
    ServiceUnavailable,
    PortUnavailable,
    ConnectionFailure,
    FilesystemBlocksExhausted,
    FilesystemInodesExhausted,
    QuotaOrProcessLimit,
    PackageConstraintConflict,
    ExistingResource,
    ResourceAlreadyClaimed,
}

impl Cause {
    pub(super) fn description(self) -> &'static str {
        match self {
            Self::InvocationRejected => "The captured invocation used an option or subcommand that its parser rejected.",
            Self::MissingEntry => "The referenced entry is absent from its accessible parent directory.",
            Self::MissingParent => "A parent directory of the referenced entry is absent.",
            Self::NonDirectoryComponent => "A component of the referenced path is an existing entry that cannot be traversed as a directory.",
            Self::UnexpectedDirectory => "The referenced operand resolves to a directory where the command expected another resource type.",
            Self::UnexpectedFile => "The native command requires a directory, but the scoped operand resolves to a regular file.",
            Self::IncompatibleFormat => "The input header identifies a different format from the one named by the failing command.",
            Self::InvalidContent => "The input may contain invalid or incomplete data.",
            Self::TargetAccessDenied => "The current diagnosis identity is denied the identified access mode on the referenced entry.",
            Self::DirectoryTraversalDenied => "The current diagnosis identity cannot traverse a parent of the referenced entry.",
            Self::AccessPolicyOrRuntimeIdentity => "The original runtime identity, operation, or access policy may differ from the local observation.",
            Self::MissingDependency => "A required executable, module, or library may be missing.",
            Self::DependencyNotVisible => "The named dependency was not visible in the interpreter that ran the invocation.",
            Self::DependencyOutsideRuntime => "A dependency may exist outside the runtime used for the invocation.",
            Self::UnsupportedVersion => "An installed version may fall outside the supported range.",
            Self::RuntimeMismatch => "The runtime or process environment may differ from the operation's requirements.",
            Self::InvalidJsonConfiguration => "The scoped configuration failed strict JSON parsing.",
            Self::InvalidConfiguration => "The effective configuration may contain a rejected setting or invalid syntax.",
            Self::IncorrectConfigurationSelected => "The invocation may have selected a different configuration than intended.",
            Self::ServiceUnavailable => "The expected service may be stopped or unavailable.",
            Self::PortUnavailable => "The intended local port may be unavailable.",
            Self::ConnectionFailure => "The connection may be failing before reaching the intended service.",
            Self::FilesystemBlocksExhausted => "The observed filesystem reports zero bytes available.",
            Self::FilesystemInodesExhausted => "The observed filesystem reports zero inodes available.",
            Self::QuotaOrProcessLimit => "A quota or per-process limit may have been exhausted.",
            Self::PackageConstraintConflict => "Installed or candidate packages may have incompatible constraints.",
            Self::ExistingResource => "The referenced entry already exists in the scoped filesystem.",
            Self::ResourceAlreadyClaimed => "An existing process or operation may already own the resource.",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Confidence {
    Unresolved,
    Supported,
    Contradicted,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum PossibleAction {
    CorrectInvocation,
    CorrectResourceReference,
    SelectCompatibleInput,
    CorrectPermission,
    ResolveDependency,
    SelectCompatibleVersion,
    CorrectEnvironment,
    CorrectConfiguration,
    ResolveServiceOrConnection,
    ReviewResourceOwnership,
    ReviewStorageOrLimits,
}

#[derive(Debug, Serialize)]
pub(super) struct Hypothesis {
    pub(super) cause: Cause,
    description: &'static str,
    pub(super) confidence: Confidence,
    pub(super) supporting_observations: Vec<usize>,
    pub(super) contradicting_observations: Vec<usize>,
    pub(super) missing_evidence: Vec<Check>,
    applicable_checks: Vec<Check>,
    confidence_justification: &'static str,
    compatibility_requirements: &'static str,
    possible_actions: &'static [PossibleAction],
    #[serde(skip)]
    requirements: &'static [(Check, Expect)],
}

impl Hypothesis {
    fn new(
        cause: Cause,
        requirements: &'static [(Check, Expect)],
        compatibility_requirements: &'static str,
        possible_actions: &'static [PossibleAction],
    ) -> Self {
        let checks: Vec<_> = requirements.iter().map(|(check, _)| *check).collect();
        Self {
            cause,
            description: cause.description(),
            confidence: Confidence::Unresolved,
            supporting_observations: Vec::new(),
            contradicting_observations: Vec::new(),
            missing_evidence: checks.clone(),
            applicable_checks: checks,
            confidence_justification:
                "The captured failure makes this cause possible. Additional evidence is required.",
            compatibility_requirements,
            possible_actions,
            requirements,
        }
    }

    pub(super) fn evaluate(&mut self, index: usize, observation: &Observation) {
        if self.confidence == Confidence::Contradicted {
            return;
        }
        let Some((_, expectation)) = self
            .requirements
            .iter()
            .find(|(check, _)| *check == observation.check)
        else {
            return;
        };
        let Some(supports) = expectation.evaluate(observation.check, observation.result) else {
            return;
        };
        self.missing_evidence
            .retain(|check| *check != observation.check);
        if supports && !matches!(expectation, Expect::ContextOnly) {
            self.supporting_observations.push(index);
        }
        if !supports {
            self.contradicting_observations.push(index);
            self.confidence = Confidence::Contradicted;
            self.confidence_justification = "A discriminating observation contradicted this explanation for the observed state.";
        } else if self.missing_evidence.is_empty() && !self.supporting_observations.is_empty() {
            self.confidence = Confidence::Supported;
            self.confidence_justification = if self.cause == Cause::InvocationRejected {
                "The captured native parser diagnostic is bound to an argument in the original invocation."
            } else {
                "The scoped post-failure observations satisfy the required checks for this cause."
            };
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Expect {
    Is(Outcome),
    FormatMismatch,
    NoBlocks,
    NoInodes,
    EndpointFailure,
    ContextOnly,
}

impl Expect {
    fn evaluate(self, check: Check, actual: Outcome) -> Option<bool> {
        match (self, actual) {
            (_, Outcome::Unavailable | Outcome::ScopeRejected) => None,
            (Self::ContextOnly, _) => Some(true),
            (Self::EndpointFailure, observed) => Some(matches!(
                observed,
                Outcome::EndpointRefused
                    | Outcome::EndpointNameUnresolved
                    | Outcome::EndpointTimedOut
            )),
            (Self::Is(Outcome::Absent | Outcome::Traversable), Outcome::TraversalDenied) => None,
            (Self::Is(_), Outcome::Absent | Outcome::NonDirectoryComponent)
                if matches!(
                    check,
                    Check::EffectivePermissions | Check::JsonConfigurationSyntax
                ) =>
            {
                None
            }
            (Self::Is(expected), observed) => Some(expected == observed),
            (Self::FormatMismatch, Outcome::FileFormat { actual, required }) => {
                Some(actual != required)
            }
            (
                Self::NoBlocks,
                Outcome::Capacity {
                    available_bytes, ..
                },
            ) => Some(available_bytes == 0),
            (
                Self::NoInodes,
                Outcome::Capacity {
                    available_inodes: Some(available_inodes),
                    ..
                },
            ) => Some(available_inodes == 0),
            _ => None,
        }
    }
}

pub(super) fn plan(category: ErrorCategory, observer: &Observer<'_>) -> Vec<Hypothesis> {
    use Cause::*;
    use Check::*;
    use Expect::*;
    use PossibleAction::*;

    const PATH: &str = "The observed path must refer to the same entry and filesystem namespace as the failed invocation.";
    const INPUT: &str =
        "The observed input and expected format must apply to the original command mode.";
    const ACCESS: &str = "The access mode, runtime identity, mount namespace, and policy must match the failed operation.";
    const RUNTIME: &str = "The evidence must describe the actual interpreter, executable, and environment used by the failed operation.";
    const CONFIG: &str = "The effective source, precedence, and schema must match the installed version and operation.";
    const SERVICE: &str =
        "The endpoint, expected service, protocol, and namespace must match the original request.";
    const STORAGE: &str =
        "The filesystem or limit must be the one the original operation exhausted.";

    match category {
        ErrorCategory::InvalidOption | ErrorCategory::InvalidSubcommand | ErrorCategory::UnsupportedOption => vec![Hypothesis::new(
            InvocationRejected,
            &[(NativeInvocation, Is(Outcome::InvocationRejected))],
            "The rejected argument and its alternative must apply to the installed command and invocation.",
            &[CorrectInvocation],
        )],
        ErrorCategory::MissingResource => vec![
            Hypothesis::new(MissingEntry, &[(FilesystemExistence, Is(Outcome::Absent)), (DirectoryTraversal, Is(Outcome::Traversable))], PATH, &[CorrectResourceReference]),
            Hypothesis::new(MissingParent, &[(FilesystemExistence, Is(Outcome::Absent)), (DirectoryTraversal, Is(Outcome::Absent))], PATH, &[CorrectResourceReference]),
            Hypothesis::new(NonDirectoryComponent, &[(FilesystemExistence, Is(Outcome::NonDirectoryComponent))], PATH, &[CorrectResourceReference]),
        ],
        ErrorCategory::InvalidInput if observer.expects_directory() => vec![Hypothesis::new(UnexpectedFile, &[(ResourceType, Is(Outcome::RegularFile))], PATH, &[CorrectResourceReference])],
        ErrorCategory::InvalidInput => {
            let mut candidates = vec![
                Hypothesis::new(UnexpectedDirectory, &[(ResourceType, Is(Outcome::Directory))], PATH, &[CorrectResourceReference]),
                Hypothesis::new(InvalidContent, &[(ResourceType, Is(Outcome::RegularFile)), (RuntimeInputValidity, ContextOnly)], INPUT, &[SelectCompatibleInput]),
            ];
            if observer.can_attempt(FileFormat) || observer.resource().is_some() {
                candidates.push(Hypothesis::new(IncompatibleFormat, &[(FileFormat, FormatMismatch)], INPUT, &[SelectCompatibleInput]));
            }
            candidates
        }
        ErrorCategory::PermissionDenied => vec![
            Hypothesis::new(TargetAccessDenied, &[(EffectivePermissions, Is(Outcome::AccessDenied))], ACCESS, &[CorrectPermission]),
            Hypothesis::new(DirectoryTraversalDenied, &[(DirectoryTraversal, Is(Outcome::TraversalDenied))], ACCESS, &[CorrectPermission]),
            Hypothesis::new(AccessPolicyOrRuntimeIdentity, &[(EnvironmentCompatibility, ContextOnly)], ACCESS, &[CorrectEnvironment]),
        ],
        ErrorCategory::DependencyUnavailable if observer.has_verified_runtime() => vec![
            Hypothesis::new(DependencyOutsideRuntime, &[(DependencyAvailability, Is(Outcome::ModuleNotVisible)), (EnvironmentCompatibility, Is(Outcome::CompatibleProjectInterpreter))], RUNTIME, &[CorrectEnvironment]),
        ],
        ErrorCategory::DependencyUnavailable if observer.can_attempt(DependencyAvailability) => vec![
            Hypothesis::new(DependencyNotVisible, &[(DependencyAvailability, Is(Outcome::ModuleNotVisible))], RUNTIME, &[ResolveDependency, CorrectEnvironment]),
        ],
        ErrorCategory::DependencyUnavailable => vec![
            Hypothesis::new(MissingDependency, &[(ExecutableResolution, ContextOnly), (DependencyAvailability, ContextOnly)], RUNTIME, &[ResolveDependency]),
            Hypothesis::new(DependencyOutsideRuntime, &[(ExecutableResolution, ContextOnly), (EnvironmentCompatibility, ContextOnly)], RUNTIME, &[CorrectEnvironment]),
        ],
        ErrorCategory::VersionIncompatible => vec![
            Hypothesis::new(UnsupportedVersion, &[(RequiredVersion, Is(Outcome::BelowMinimumVersion))], RUNTIME, &[SelectCompatibleVersion]),
            Hypothesis::new(RuntimeMismatch, &[(InstalledVersion, ContextOnly), (EnvironmentCompatibility, ContextOnly)], RUNTIME, &[CorrectEnvironment]),
        ],
        ErrorCategory::PackageConflict => vec![
            Hypothesis::new(PackageConstraintConflict, &[(PackageOwnership, ContextOnly), (PackageInstallation, ContextOnly), (InstalledVersion, ContextOnly), (DependencyAvailability, ContextOnly)], RUNTIME, &[ResolveDependency, SelectCompatibleVersion]),
            Hypothesis::new(RuntimeMismatch, &[(EnvironmentCompatibility, ContextOnly)], RUNTIME, &[CorrectEnvironment]),
        ],
        ErrorCategory::ConfigurationInvalid => vec![
            Hypothesis::new(InvalidJsonConfiguration, &[(JsonConfigurationSyntax, Is(Outcome::InvalidJson))], CONFIG, &[CorrectConfiguration]),
            Hypothesis::new(InvalidConfiguration, &[(InstalledVersion, ContextOnly), (ConfigurationValidity, ContextOnly)], CONFIG, &[CorrectConfiguration]),
            Hypothesis::new(IncorrectConfigurationSelected, &[(EnvironmentCompatibility, ContextOnly), (ConfigurationValidity, ContextOnly)], CONFIG, &[CorrectConfiguration]),
        ],
        ErrorCategory::MissingEnvironment => vec![
            Hypothesis::new(RuntimeMismatch, &[(EnvironmentCompatibility, ContextOnly)], RUNTIME, &[CorrectEnvironment]),
            Hypothesis::new(IncorrectConfigurationSelected, &[(ConfigurationValidity, ContextOnly)], CONFIG, &[CorrectConfiguration]),
        ],
        ErrorCategory::ServiceUnavailable if observer.can_attempt(ServiceAvailability) => vec![
            Hypothesis::new(ServiceUnavailable, &[(ServiceAvailability, Is(Outcome::ServiceUnitMissing))], SERVICE, &[ResolveServiceOrConnection]),
        ],
        ErrorCategory::NetworkFailure if observer.endpoint_failure().is_some() => vec![
            Hypothesis::new(ConnectionFailure, &[(PortAvailability, EndpointFailure)], SERVICE, &[ResolveServiceOrConnection]),
        ],
        ErrorCategory::ServiceUnavailable | ErrorCategory::NetworkFailure => vec![
            Hypothesis::new(ServiceUnavailable, &[(ServiceAvailability, ContextOnly)], SERVICE, &[ResolveServiceOrConnection]),
            Hypothesis::new(ConnectionFailure, &[(PortAvailability, ContextOnly), (EnvironmentCompatibility, ContextOnly)], SERVICE, &[ResolveServiceOrConnection]),
        ],
        ErrorCategory::ResourceConflict => vec![
            Hypothesis::new(ExistingResource, &[(FilesystemExistence, Is(Outcome::Present))], PATH, &[ReviewResourceOwnership]),
            Hypothesis::new(PortUnavailable, &[(PortAvailability, ContextOnly)], SERVICE, &[ResolveServiceOrConnection]),
            Hypothesis::new(ResourceAlreadyClaimed, &[(ServiceAvailability, ContextOnly)], PATH, &[ReviewResourceOwnership]),
        ],
        ErrorCategory::ResourceExhausted => vec![
            Hypothesis::new(FilesystemBlocksExhausted, &[(StorageAvailability, NoBlocks)], STORAGE, &[ReviewStorageOrLimits]),
            Hypothesis::new(FilesystemInodesExhausted, &[(StorageAvailability, NoInodes)], STORAGE, &[ReviewStorageOrLimits]),
            Hypothesis::new(QuotaOrProcessLimit, &[(StorageQuota, ContextOnly)], STORAGE, &[ReviewStorageOrLimits]),
        ],
        _ => Vec::new(),
    }
}
