//! What a cloud's PowerShell cmdlets destroy.
//!
//! A cmdlet is taken as a cloud's by its noun, and as destroying by its verb.

use super::cmdlet_tables::{
    AWS_DESTROYS, AWS_PREFIXES, AZURE_KEEPS, AZURE_LOCAL, ENTRA_KEEPS, EXCHANGE_DEVICES,
    NOT_CLOUD_NOUNS,
};
use crate::unit::{Arg, Flagged, Unit};

/// Returns what a cmdlet of a cloud's PowerShell modules destroys.
///
/// The cmdlet is found by its name and, for a stop, its `-Terminate` switch.
/// The name is the key: lower case, without a module's qualifier. The answer
/// is the reason a prompt shows, and whether the cmdlet is sure to destroy,
/// may, or does not. A cmdlet is a cloud's when its noun starts with one of
/// the cloud's prefixes (see [`cloud_of`]). It destroys by its verb:
///
/// - `Remove-`, in every cloud: `Remove-AzVM`, `Remove-AzureRmResourceGroup`,
///   `Remove-EC2Instance`, `Remove-S3Bucket`, `Remove-GcsBucket`,
///   `Remove-GkeCluster` and `Remove-MgUser` delete what they name.
/// - `Clear-` and `Reset-` of Azure, Google Cloud, Microsoft Entra and
///   Microsoft 365. They wipe what a resource holds or set it back. For
///   example, `Clear-AzRedisCache` flushes a cache, and `Reset-AzRedisCache`
///   reboots it and may lose its data. Also, `Reset-GcSqlSslConfig` deletes
///   an instance's client certificates, and
///   `Clear-MgDeviceManagementManagedDevice` wipes a device. The exceptions
///   are the nouns of those modules that only set a setting back, flush a
///   cache of responses, reset a counter or reboot a gateway
///   ([`AZURE_KEEPS`], [`ENTRA_KEEPS`]). A noun of such a prefix that no list
///   names is still taken as one that wipes.
/// - `Clear-` and `Reset-` of AWS, by the whole noun. The AWS prefixes are
///   short, so other modules' nouns start like them (`Clear-SPLogLevel`, of
///   the `SharePoint` module, like `SP`). AWS's own `Reset-` cmdlets mostly
///   set one attribute back (`Reset-EC2ImageAttribute`). Only the cmdlets of
///   [`AWS_DESTROYS`] destroy (`Clear-SQSQueue` purges a queue,
///   `Reset-RDSDBParameterGroup` sets a database's parameters back).
/// - `Unregister-`, for AWS and Azure. AWS names its deregister and
///   disassociate verbs so (`Unregister-EC2Image` deregisters an image,
///   `Unregister-ELB2Target` takes targets off a load balancer). Azure's take
///   a provider or a server off a subscription. Google Cloud's and Microsoft
///   Graph's modules have no `Unregister-` cmdlet.
/// - `Disable-` of a key or a backup, in every cloud: a noun that ends in
///   `key` or `keys`, or names a backup or a retention (`Disable-KMSKey`,
///   `Disable-AzRecoveryServicesBackupProtection`,
///   `Disable-AzStorageDeleteRetentionPolicy`). Other `Disable-` cmdlets
///   (`Disable-KMSKeyRotation`) are left to the rules that read them.
/// - For AWS, `Stop-EC2Instance` with `-Terminate` (see [`terminates`]). It
///   counts too on a line that sets `$PSDefaultParameterValues` (`defaults`,
///   see [`Split::sets_defaults`]), which may give it the switch.
/// - For AWS, the cmdlets of [`AWS_DESTROYS`] of other verbs. These are the
///   `Stop-` cmdlets AWS's terminate operations are named, `Close-ORGAccount`,
///   and the deletes AWS names with another verb. They also include
///   `Request-KMSKeyDeletion`, which schedules a key's deletion.
/// - Exchange's mobile devices ([`EXCHANGE_DEVICES`]), in Exchange and
///   Microsoft 365. `Clear-` wipes the phone (`Clear-ActiveSyncDevice`,
///   `Clear-MobileDevice`). `Remove-` takes the device, or a rule for
///   devices, off the organization.
///
/// The guard cannot tell a scratch resource from one that matters. So each
/// destroys whatever its other parameters, `-WhatIf` among them. A quoted
/// `'-WhatIf'` is a value, and the guard reads both as the same word. A
/// program whose name has an extension is no cmdlet (see [`has_extension`]).
pub(super) fn cloud_cmdlet(
    key: &str,
    args: &[Arg],
    defaults: bool,
) -> Option<(Flagged, &'static str)> {
    use Cloud::{Aws, Azure, Entra, Google};
    let (verb, noun) = key.split_once('-')?;
    if EXCHANGE_DEVICES
        .iter()
        .any(|device| noun.starts_with(device))
    {
        let reason = match verb {
            "clear" => "wipes a mobile device through Exchange or Microsoft 365",
            "remove" => "removes a mobile device or its rules from Exchange or Microsoft 365",
            _ => return None,
        };
        return Some((Flagged::Written, reason));
    }
    if let Ok(found) = AWS_DESTROYS.binary_search_by(|(name, _)| (*name).cmp(key)) {
        return Some((Flagged::Written, AWS_DESTROYS[found].1));
    }
    let (cloud, rest) = cloud_of(noun)?;
    let keeps_setting = match cloud {
        Azure => AZURE_KEEPS.contains(&(verb, rest)),
        Entra => ENTRA_KEEPS.contains(&(verb, rest.strip_prefix("beta").unwrap_or(rest))),
        Aws | Google => false,
    };
    let reason = match (verb, cloud) {
        ("remove", Azure) => "deletes Azure resources",
        ("remove", Google) => "deletes Google Cloud resources",
        ("remove", Aws) => "deletes AWS resources",
        ("remove", Entra) => "deletes Microsoft Entra or Microsoft 365 objects",
        ("clear" | "reset", Aws) => return None,
        ("clear" | "reset", _) if keeps_setting => return None,
        ("clear", Azure) => "clears data in Azure",
        ("clear", Google) => "clears data in Google Cloud",
        ("clear", Entra) => "clears data in Microsoft Entra or Microsoft 365",
        ("reset", Azure) => "resets Azure resources",
        ("reset", Google) => "resets Google Cloud resources",
        ("reset", Entra) => "resets Microsoft Entra or Microsoft 365 objects",
        ("unregister", Azure) => "deregisters Azure resources",
        ("unregister", Aws) => "deregisters AWS resources",
        ("disable", _) if !keeps(rest) => return None,
        ("disable", Azure) => "disables a key or a backup in Azure",
        ("disable", Google) => "disables a key or a backup in Google Cloud",
        ("disable", Aws) => "disables a key or a backup in AWS",
        ("disable", Entra) => "disables a key in Microsoft Entra or Microsoft 365",
        ("stop", Aws) if noun == "ec2instance" => {
            return Some(match terminates(args) {
                Terminate {
                    flagged: Flagged::Absent,
                    named: false,
                } if defaults => (
                    Flagged::Written,
                    "may terminate EC2 instances with a default parameter value the line sets",
                ),
                Terminate { flagged, .. } => (flagged, "terminates EC2 instances"),
            });
        }
        _ => return None,
    };
    Some((Flagged::Written, reason))
}

/// Returns the cloud of a cmdlet's noun, and the noun past the cloud's prefix.
///
/// The noun is the key's part after the verb's dash. The prefixes are:
/// - `Az` (with `AzureRM`, `Azure` and `AzureAD`) for Azure;
/// - every service prefix of the AWS Tools ([`AWS_PREFIXES`], the longest
///   that starts it) for AWS;
/// - `Gc`, `Gke` and `Bq` for Google Cloud;
/// - `Mg`, `Entra` and `Msol` for Microsoft Entra and Microsoft 365.
///
/// A prefix with nothing after it names no cmdlet of the cloud.
///
/// PowerShell reads a cmdlet's name in any case, so the prefix is read in
/// lower case too. A noun of another module that starts like one is told
/// apart by [`NOT_CLOUD_NOUNS`] (`Remove-SmbShare`, `Remove-LocalUser`,
/// `Clear-Content`, `Unregister-ScheduledTask`). That holds unless a longer
/// AWS prefix starts it too (`Remove-SecurityIRResourceTag` against
/// `secur`). The cmdlets that only change the module's own settings on this
/// machine (`Remove-AzContext`, `Clear-AzDefault`) are of no cloud.
fn cloud_of(noun: &str) -> Option<(Cloud, &str)> {
    let after = |prefix: &str| noun.strip_prefix(prefix).filter(|rest| !rest.is_empty());
    let aws = AWS_PREFIXES
        .iter()
        .filter(|prefix| after(prefix).is_some())
        .max_by_key(|prefix| prefix.len());
    let other = NOT_CLOUD_NOUNS
        .iter()
        .filter(|other| noun.starts_with(**other))
        .map(|other| other.len())
        .max();
    if let Some(other) = other {
        if aws.is_none_or(|aws| aws.len() <= other) {
            return None;
        }
    }
    if let Some(rest) = after("az") {
        let rest = ["urerm", "ure"]
            .iter()
            .find_map(|family| rest.strip_prefix(family))
            .unwrap_or(rest);
        return (!AZURE_LOCAL.contains(&rest)).then_some((Cloud::Azure, rest));
    }
    if let Some(rest) = ["gc", "gke", "bq"].iter().find_map(|prefix| after(prefix)) {
        return Some((Cloud::Google, rest));
    }
    if let Some(rest) = aws.and_then(|prefix| after(prefix)) {
        return Some((Cloud::Aws, rest));
    }
    ["mg", "entra", "msol"]
        .iter()
        .find_map(|prefix| after(prefix))
        .map(|rest| (Cloud::Entra, rest))
}

/// The clouds whose PowerShell modules [`cloud_cmdlet`] reads.
#[derive(Clone, Copy)]
enum Cloud {
    Azure,
    Aws,
    Google,
    /// Microsoft Entra and Microsoft 365.
    Entra,
}

/// Returns whether a `Disable-` cmdlet's noun, after its cloud's prefix, names what keeps data.
///
/// It names one when it names a key (`KMSKey`, ending in `key` or `keys`), a
/// backup or a retention. Disabling one makes it unreadable or stops keeping it.
fn keeps(rest: &str) -> bool {
    rest.ends_with("key")
        || rest.ends_with("keys")
        || rest.contains("backup")
        || rest.contains("retention")
}

/// Whether `Stop-EC2Instance` terminates, and whether its switch is named.
struct Terminate {
    /// Whether the `-Terminate` switch is on, or may be.
    flagged: Flagged,
    /// Whether the switch is named at all.
    ///
    /// A default parameter value for the switch does not change a switch that
    /// is named.
    named: bool,
}

/// Returns whether `Stop-EC2Instance` terminates, and whether its switch is named.
///
/// It terminates when its `-Terminate` switch is written, or may be. The
/// switch is read by any prefix of its name in any case (`-Term`). None of
/// the cmdlet's other parameters starts with a `t`.
///
/// A value bound with a colon says which: `$false` or `0` is off, `$true` or
/// `1` on, and a dynamic one may be either. A splat (`@p`) may hold the switch.
/// A variable given as an argument (`-InstanceId $id`) cannot: its value is a
/// value whatever it holds.
///
/// PowerShell also binds what the line does not write for the cmdlet. It
/// binds a default parameter value, which the caller reads (see
/// [`cloud_cmdlet`]). It also binds the properties of the objects piped to
/// it, which the guard does not read.
fn terminates(args: &[Arg]) -> Terminate {
    let mut unread = crate::detect::files::splatted(args);
    let mut named = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else { continue };
        if text == "--" {
            break;
        }
        let Some(name) = text
            .strip_prefix('-')
            .filter(|name| name.starts_with(|c: char| c.is_ascii_alphabetic()))
        else {
            continue;
        };
        let colon = name.ends_with(':');
        let name = name.trim_end_matches(':').to_ascii_lowercase();
        let value = if colon { iter.next() } else { None };
        if !"terminate".starts_with(name.as_str()) {
            continue;
        }
        named = true;
        let Some(value) = value else {
            return Terminate {
                flagged: Flagged::Written,
                named: true,
            };
        };
        let value = value.text().to_ascii_lowercase();
        match value.as_str() {
            "$true" | "1" => {
                return Terminate {
                    flagged: Flagged::Written,
                    named: true,
                }
            }
            "$false" | "0" => {}
            _ => unread = true,
        }
    }
    Terminate {
        flagged: Flagged::Absent.or_unread(unread),
        named,
    }
}

/// Returns whether the unit's program has a `.` in it.
///
/// The `.` is looked for after its folder or module qualifier
/// (`clear-cache.cmd`, `Remove-Old.ps1`). Such a program is a program or
/// script found on the path. It is never a module's cmdlet, whose noun has no
/// `.`. Its key has the extension taken off, so the name as written is read.
pub(super) fn has_extension(unit: &Unit) -> bool {
    unit.program.known().is_some_and(|program| {
        program
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(program)
            .trim_end_matches(['.', ' '])
            .contains('.')
    })
}
