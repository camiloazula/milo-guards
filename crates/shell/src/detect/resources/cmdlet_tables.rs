//! The tables the cmdlet rule reads.
//!
//! They hold the AWS cmdlets that destroy, and the Azure and Microsoft Entra
//! nouns that only set something back. They also hold the nouns each cloud's
//! module starts with.

/// The nouns of Exchange's cmdlets for mobile devices.
///
/// They are in Exchange Server and Exchange Online (Microsoft 365). They are
/// `ActiveSyncDevice` and its newer name `MobileDevice`, with the nouns that
/// start with them (`ActiveSyncDeviceAccessRule`, `ActiveSyncDeviceClass`).
/// The first starts like the AWS prefix `act`, and is read here before it.
pub(super) const EXCHANGE_DEVICES: &[&str] = &["activesyncdevice", "mobiledevice"];

/// The AWS cmdlets that destroy beyond `Remove-` and `Unregister-`, by key.
///
/// Keys are in lower case and sorted, so a search finds one. Each has the
/// reason it gives. The list is checked against the cmdlet reference of AWS
/// Tools for PowerShell v5 and the API operation each calls.
///
/// - The `Clear-` cmdlets that wipe data: a queue purged (`PurgeQueue`), a
///   connection's stored authorization taken off (`DeauthorizeConnection`)
///   and an index's query suggestions. Its other `Clear-` cmdlets flush a
///   cache of responses (`Clear-AGStageCache`, `Clear-ASYNApiCache`), unset
///   a default (`Clear-IOTDefaultAuthorizer`) or release locks.
/// - The `Reset-` cmdlets that wipe data or a credential, or set a set of
///   values tuned by hand back. They are a graph emptied, a database
///   backtracked (`Reset-RDSDBCluster`), a workspace rebuilt, a channel's
///   content, a storage gateway's cache disks, a job's bookmark and a group's
///   deployments. They are also a password, PIN, service credential or a
///   token vault's key, a parameter group, a landing zone, a baseline or a
///   control. The two named after disassociate and unlabel operations count
///   too. Its other `Reset-` cmdlets set one attribute or setting back
///   (`Reset-EC2ImageAttribute`, `Reset-EC2EbsDefaultKmsKeyId`,
///   `Reset-SSMServiceSetting`, log levels). Others invalidate a cache of
///   builds or responses, log devices out or roll back the caller's own
///   transaction.
/// - The `Stop-` cmdlets AWS's terminate operations are named (`Terminate*`).
///   They stop an Elastic Beanstalk environment, an EMR cluster, an instance of
///   an Auto Scaling group, a workflow execution, a job, a recovery instance, a
///   microVM, a session, a connection. The other `Stop-` cmdlets stop what can
///   start again, or cancel (`Stop-KMSKeyDeletion` cancels a deletion).
/// - `Close-ORGAccount`, which closes a member account of an organization.
/// - The deletes AWS names with another verb:
///   - `Uninstall-` (a workflow or activity type);
///   - `Dismount-FSXAndDeleteS3AccessPoint`;
///   - `Unlock-BAKRecoveryPoint`, which deletes a continuous backup's
///     recovery point;
///   - `Start-` (a remote file, configuration items, a monitor, an approval
///     team);
///   - `New-PERSDataDeletionJob`;
///   - the batch deletes named `New-` (the `BCMPC` modifications and usage
///     of a bill scenario or a workload estimate), `Set-` and `Group-`;
///   - `Start-EBEnvironmentRebuild`, which deletes and recreates an
///     environment's resources;
///   - `Invoke-NEPTFastReset`, which removes a Neptune graph's data.
/// - `Request-KMSKeyDeletion`, which schedules a key's deletion.
pub(super) const AWS_DESTROYS: &[(&str, &str)] = &[
    ("clear-cweconnection", "clears data in AWS"),
    ("clear-evbconnection", "clears data in AWS"),
    ("clear-kndrquerysuggestion", "clears data in AWS"),
    ("clear-sqsqueue", "clears data in AWS"),
    ("close-orgaccount", "closes an AWS account"),
    (
        "dismount-fsxanddeletes3accesspoint",
        "deletes AWS resources",
    ),
    ("group-chmvodeletephonenumber", "deletes AWS resources"),
    ("invoke-neptfastreset", "clears data in AWS"),
    (
        "new-bcmpcdeletebillscenariocommitmentmodification",
        "deletes AWS resources",
    ),
    (
        "new-bcmpcdeletebillscenariousagemodification",
        "deletes AWS resources",
    ),
    (
        "new-bcmpcdeleteworkloadestimateusage",
        "deletes AWS resources",
    ),
    ("new-persdatadeletionjob", "deletes AWS resources"),
    ("request-kmskeydeletion", "schedules a KMS key's deletion"),
    ("reset-actenabledbaseline", "resets AWS resources"),
    ("reset-actenabledcontrol", "resets AWS resources"),
    ("reset-actlandingzone", "resets AWS resources"),
    ("reset-bacctokenvaultkeymaterial", "resets AWS resources"),
    ("reset-cgipuserpasswordadmin", "resets AWS resources"),
    ("reset-chmpersonalpin", "resets AWS resources"),
    ("reset-docdbclusterparametergroup", "resets AWS resources"),
    ("reset-dsuserpassword", "resets AWS resources"),
    ("reset-dzenvironmentrole", "resets AWS resources"),
    ("reset-eccacheparametergroup", "resets AWS resources"),
    ("reset-ggdeployment", "resets AWS resources"),
    ("reset-gluejobbookmark", "resets AWS resources"),
    ("reset-iamservicespecificcredential", "resets AWS resources"),
    ("reset-mdbparametergroup", "resets AWS resources"),
    ("reset-mpv2channelstate", "resets AWS resources"),
    ("reset-mpv2originendpointstate", "resets AWS resources"),
    ("reset-neptggraph", "resets AWS resources"),
    ("reset-nptdbclusterparametergroup", "resets AWS resources"),
    ("reset-nptdbparametergroup", "resets AWS resources"),
    ("reset-rdsdbcluster", "resets AWS resources"),
    ("reset-rdsdbclusterparametergroup", "resets AWS resources"),
    ("reset-rdsdbparametergroup", "resets AWS resources"),
    ("reset-rsclusterparametergroup", "resets AWS resources"),
    ("reset-sgcache", "resets AWS resources"),
    ("reset-ssmparameterversionlabel", "resets AWS resources"),
    ("reset-wksworkspace", "resets AWS resources"),
    ("reset-wmpassword", "resets AWS resources"),
    ("set-bdrbatchdeleteevaluationjob", "deletes AWS resources"),
    (
        "set-qsbatchdeletetopicreviewedanswer",
        "deletes AWS resources",
    ),
    ("set-smdeleteclusternode", "deletes AWS resources"),
    (
        "start-adsbatchdeleteconfigurationtask",
        "deletes AWS resources",
    ),
    (
        "start-ebenvironmentrebuild",
        "deletes and recreates AWS resources",
    ),
    ("start-emldeletemonitordeployment", "deletes AWS resources"),
    (
        "start-mpaactiveapprovalteamdeletion",
        "deletes AWS resources",
    ),
    ("start-tfrremotedelete", "deletes AWS resources"),
    (
        "stop-asinstanceinautoscalinggroup",
        "terminates AWS resources",
    ),
    ("stop-batservicejob", "terminates AWS resources"),
    ("stop-batservicejobcollection", "terminates AWS resources"),
    ("stop-ebenvironment", "terminates AWS resources"),
    ("stop-ec2clientvpnconnection", "terminates AWS resources"),
    ("stop-edrsrecoveryinstance", "terminates AWS resources"),
    ("stop-emrjobflow", "terminates AWS resources"),
    ("stop-emrserverlesssession", "terminates AWS resources"),
    ("stop-emrsession", "terminates AWS resources"),
    ("stop-gmlgamesession", "terminates AWS resources"),
    ("stop-gmlsstreamsession", "terminates AWS resources"),
    ("stop-lmvm2microvm", "terminates AWS resources"),
    ("stop-orgresponsibilitytransfer", "terminates AWS resources"),
    ("stop-ssmsession", "terminates AWS resources"),
    ("stop-swfworkflowexecution", "terminates AWS resources"),
    ("uninstall-swfactivitytype", "deletes AWS resources"),
    ("uninstall-swfworkflowtype", "deletes AWS resources"),
    ("unlock-bakrecoverypoint", "deletes AWS resources"),
];

/// The `Clear-` and `Reset-` cmdlets of the Az modules that destroy nothing.
///
/// Their `AzureRM` and `AzureAD` names count too. Each is keyed by verb and
/// the noun after the prefix. The list is checked against the Az 16.5.0
/// reference and the `AzureAD` module's. They are:
/// - a cache of responses purged from a CDN;
/// - a gateway, connection or router reset (rebooted);
/// - a rule's counter;
/// - a Spark session's timeout;
/// - a group renewed (`Reset-AzureADMSLifeCycleGroup`).
///
/// Every other `Clear-` and `Reset-` of Azure destroys:
/// - a soft-deleted store purged;
/// - a cache wiped;
/// - a node reimaged;
/// - a password, key, shared key, certificate or publishing profile reset;
/// - a server's, database's, workspace's or pool's auditing, threat
///   protection or vulnerability assessment settings removed
///   (`Reset-AzSynapseSqlAuditSetting`), as `Remove-AzSqlServerAudit`
///   removes them;
/// - a rule baseline tuned by hand removed
///   (`Clear-AzSqlDatabaseVulnerabilityAssessmentRuleBaseline`).
pub(super) const AZURE_KEEPS: &[(&str, &str)] = &[
    ("clear", "cdnendpointcontent"),
    ("clear", "frontdoorcdnendpointcontent"),
    ("reset", "admslifecyclegroup"),
    ("reset", "hubrouter"),
    ("reset", "p2svpngateway"),
    ("reset", "paloaltonetworkslocalrulecounter"),
    ("reset", "synapsesparksessiontimeout"),
    ("reset", "virtualnetworkgateway"),
    ("reset", "virtualnetworkgatewayconnection"),
    ("reset", "vpngateway"),
    ("reset", "vpnsitelinkconnection"),
];

/// The `Clear-` and `Reset-` cmdlets of Graph, Entra and `MSOnline` that destroy nothing.
///
/// The modules are Microsoft Graph (`Mg`, and `MgBeta` for its beta module),
/// Entra PowerShell (`Entra`, `EntraBeta`) and `MSOnline`. Each cmdlet is
/// keyed by verb and the noun after the prefix (and `Beta`). The list is
/// checked against Graph's command metadata and the Entra module's cmdlets.
/// They are:
/// - a reaction to a message taken off;
/// - a presence or its location cleared;
/// - a verified publisher unset;
/// - a workflow's quarantine lifted;
/// - a membership target cleared;
/// - an unseen count, a printer's defaults or an eDiscovery case's settings
///   set back;
/// - a group renewed.
///
/// Every other `Clear-` and `Reset-` of these modules destroys:
/// - a device or an app's data wiped;
/// - eDiscovery data purged;
/// - a password, passcode or sign-in method reset;
/// - review decisions reset;
/// - a policy set back to the system's default.
pub(super) const ENTRA_KEEPS: &[(&str, &str)] = &[
    ("clear", "applicationverifiedpublisher"),
    ("clear", "chatmessagereaction"),
    ("clear", "chatmessagereplyreaction"),
    ("clear", "chattargetedmessagereplyreaction"),
    ("clear", "communicationpresence"),
    ("clear", "communicationpresenceautomaticlocation"),
    ("clear", "communicationpresencelocation"),
    ("clear", "communicationpresenceuserpreferredpresence"),
    (
        "clear",
        "devicemanagementandroiddeviceownerenrollmentprofileenrollmenttimedevicemembershiptarget",
    ),
    (
        "clear",
        "devicemanagementconfigurationpolicyenrollmenttimedevicemembershiptarget",
    ),
    ("clear", "groupteamchannelmessagereaction"),
    ("clear", "groupteamchannelmessagereplyreaction"),
    (
        "clear",
        "groupteamchannelplannerplanbuckettaskmessagereaction",
    ),
    ("clear", "groupteamchannelplannerplantaskmessagereaction"),
    ("clear", "groupteamprimarychannelmessagereaction"),
    ("clear", "groupteamprimarychannelmessagereplyreaction"),
    (
        "clear",
        "groupteamprimarychannelplannerplanbuckettaskmessagereaction",
    ),
    (
        "clear",
        "groupteamprimarychannelplannerplantaskmessagereaction",
    ),
    (
        "clear",
        "identitygovernancelifecycleworkflowdeleteditemworkflowquarantine",
    ),
    ("clear", "identitygovernancelifecycleworkflowquarantine"),
    ("clear", "plannertaskmessagereaction"),
    (
        "clear",
        "solutionbusinessscenarioplannertaskmessagereaction",
    ),
    ("clear", "teamchannelmessagereaction"),
    ("clear", "teamchannelmessagereplyreaction"),
    ("clear", "teamchannelplannerplanbuckettaskmessagereaction"),
    ("clear", "teamchannelplannerplantaskmessagereaction"),
    ("clear", "teamprimarychannelmessagereaction"),
    ("clear", "teamprimarychannelmessagereplyreaction"),
    (
        "clear",
        "teamprimarychannelplannerplanbuckettaskmessagereaction",
    ),
    ("clear", "teamprimarychannelplannerplantaskmessagereaction"),
    ("clear", "teamworkdeletedteamchannelmessagereaction"),
    ("clear", "teamworkdeletedteamchannelmessagereplyreaction"),
    (
        "clear",
        "teamworkdeletedteamchannelplannerplanbuckettaskmessagereaction",
    ),
    (
        "clear",
        "teamworkdeletedteamchannelplannerplantaskmessagereaction",
    ),
    ("clear", "userchatmessagereaction"),
    ("clear", "userchatmessagereplyreaction"),
    ("clear", "userchattargetedmessagereplyreaction"),
    ("clear", "userpresence"),
    ("clear", "userpresenceautomaticlocation"),
    ("clear", "userpresencelocation"),
    ("clear", "userpresenceuserpreferredpresence"),
    ("reset", "complianceediscoverycasesettingtodefault"),
    ("reset", "groupunseencount"),
    ("reset", "lifecyclegroup"),
    ("reset", "printprinterdefault"),
    ("reset", "securitycaseediscoverycasesettingtodefault"),
];

/// The nouns of Azure cmdlets that change only this machine's sign-in or setup.
///
/// They change what this machine is signed in to or set up with, not the
/// cloud. They are the nouns after the prefix of:
/// - the sign-in cmdlets (`Remove-AzContext`, `Clear-AzContext`,
///   `Remove-AzureRmAccount`, an alias of `Disconnect-AzureRmAccount`);
/// - the module's defaults and configuration (`Clear-AzDefault`,
///   `Clear-AzConfig`).
pub(super) const AZURE_LOCAL: &[&str] = &["context", "account", "environment", "default", "config"];

/// The noun prefixes of the AWS Tools for PowerShell, one to a service.
///
/// They are in lower case and sorted. The list is the `ServiceNounPrefix` of
/// every service in the generator's configuration of AWS Tools 5.0.327
/// (`generator/AWSPSGeneratorLib/Config/ServiceConfig`). It adds the prefixes
/// of services that earlier versions shipped and later ones dropped: `AT`,
/// `CWEVD`, `ETS`, `FINSP`, `FNSP`, `IOTE`, `IOTED`, `IOTFH`, `LFV`, `LOM`,
/// `PAN`, `QLDB`, `QLDBS`, `ROBO`, `SSW`, `TNB`. It also adds `SimpleDB`'s
/// `SDB`. A longer prefix that starts with a shorter one (`EC2` and `ECS` with
/// `ElastiCache`'s `EC`) is kept, so the list can be checked against AWS's.
pub(super) const AWS_PREFIXES: &[&str] = &[
    "a2ir",
    "aab",
    "aar",
    "aas",
    "abc",
    "accac",
    "acct",
    "acd",
    "acm",
    "acp",
    "act",
    "adc",
    "ads",
    "af",
    "afab",
    "ag",
    "ag2",
    "agm",
    "agrc",
    "agrg",
    "ahl",
    "aiops",
    "ais",
    "amm",
    "amp",
    "ampb",
    "ampui",
    "amsh",
    "amsp",
    "appc",
    "aps",
    "arc",
    "arex",
    "art",
    "as",
    "asa",
    "asp",
    "asyn",
    "at",
    "ath",
    "audm",
    "avp",
    "awsb",
    "azs",
    "b2bi",
    "bac",
    "bacc",
    "bak",
    "baks",
    "bar",
    "bat",
    "bcmd",
    "bcmde",
    "bcmpc",
    "bcmra",
    "bda",
    "bdar",
    "bdr",
    "bdrr",
    "bgt",
    "brkt",
    "bugw",
    "c9",
    "ca",
    "cb",
    "cc",
    "cca",
    "ccas",
    "ccat",
    "ccl",
    "ccon",
    "ccs",
    "ccs2",
    "cd",
    "cdir",
    "ce",
    "cf",
    "cfg",
    "cfkv",
    "cfn",
    "cgi",
    "cgip",
    "cgis",
    "cgp",
    "cgr",
    "cgs",
    "chat",
    "chm",
    "chmid",
    "chmmg",
    "chmmp",
    "chmtg",
    "chmvo",
    "clcat",
    "cmpm",
    "cnh",
    "co",
    "coa",
    "coh",
    "comp",
    "conn",
    "connp",
    "cont",
    "cp",
    "cpf",
    "crml",
    "crs",
    "cs",
    "csd",
    "cstc",
    "cstn",
    "ct",
    "ctd",
    "cur",
    "cw",
    "cwai",
    "cwas",
    "cwe",
    "cwevd",
    "cwim",
    "cwl",
    "cwnm",
    "cwoadmn",
    "cwoam",
    "cwom",
    "cwrum",
    "cwsyn",
    "dax",
    "dc",
    "ddb",
    "ddbs",
    "df",
    "dguru",
    "dlm",
    "dms",
    "doc",
    "doce",
    "dops",
    "dp",
    "ds",
    "dsd",
    "dsql",
    "dsyn",
    "dtct",
    "dtex",
    "dz",
    "eb",
    "ebs",
    "ec",
    "ec2",
    "ec2ib",
    "ec2ic",
    "ecr",
    "ecrp",
    "ecs",
    "edrs",
    "efs",
    "eks",
    "eksau",
    "elb",
    "elb2",
    "emc",
    "emcn",
    "emi",
    "eml",
    "emp",
    "empv",
    "emr",
    "emrc",
    "emrserverless",
    "ems",
    "emsd",
    "emt",
    "eres",
    "es",
    "ets",
    "eum",
    "evb",
    "evbv2",
    "evs",
    "fd",
    "finsp",
    "fis",
    "fms",
    "fnsp",
    "frc",
    "frcq",
    "fsx",
    "ft",
    "gacl",
    "gd",
    "gdb",
    "geom",
    "geop",
    "geor",
    "gg",
    "ggv2",
    "glc",
    "glue",
    "gml",
    "gmls",
    "gs",
    "hlth",
    "hsm",
    "hsm2",
    "iam",
    "iamaa",
    "iamra",
    "iamtb",
    "ids",
    "ie",
    "ifw",
    "ins",
    "ins2",
    "intc",
    "inv",
    "iot",
    "iotda",
    "iote",
    "ioted",
    "iotfh",
    "iotj",
    "iotmi",
    "iotst",
    "iotsw",
    "iottg",
    "iottm",
    "iotw",
    "iscan",
    "ivs",
    "ivsc",
    "ivsrt",
    "kin",
    "kina",
    "kina2",
    "kinf",
    "kms",
    "kndr",
    "knrk",
    "ks",
    "kst",
    "kv",
    "kvm",
    "kvsc",
    "kvws",
    "l4e",
    "lex",
    "lfv",
    "licm",
    "lkf",
    "llms",
    "lm",
    "lmb",
    "lmbv2",
    "lmc",
    "lmus",
    "lmvm2",
    "loc",
    "lom",
    "lrsv2",
    "ls",
    "lweb",
    "lwiz",
    "mac2",
    "mas",
    "mbc",
    "mbcq",
    "mca",
    "mcat",
    "md",
    "mdb",
    "mes",
    "mgn",
    "mgrf",
    "mh",
    "mhc",
    "mho",
    "mhrs",
    "mhs",
    "mis",
    "mktd",
    "ml",
    "mm",
    "mmgr",
    "mpa",
    "mpv2",
    "mq",
    "mr",
    "msk",
    "mskc",
    "mtr",
    "mwaa",
    "mwaas",
    "nept",
    "neptg",
    "nfm",
    "nmgr",
    "nova",
    "npt",
    "nsm",
    "nwfw",
    "odb",
    "omics",
    "org",
    "os",
    "osis",
    "oss",
    "outp",
    "pan",
    "paycc",
    "paycd",
    "pc",
    "pca",
    "pcaa",
    "pcaad",
    "pcascep",
    "pcb",
    "pcc",
    "pcrm",
    "pcs",
    "pd",
    "pers",
    "perse",
    "persr",
    "pi",
    "pin",
    "pine",
    "pipes",
    "pls",
    "pol",
    "ppm",
    "pro",
    "prom",
    "qapps",
    "qbus",
    "qc",
    "qldb",
    "qldbs",
    "qs",
    "r53",
    "r53d",
    "r53gr",
    "r53p",
    "r53r",
    "r53rc",
    "ram",
    "rbin",
    "rds",
    "rdsd",
    "rek",
    "resh",
    "resp",
    "rg",
    "rgt",
    "rh2",
    "robo",
    "rrc",
    "rs",
    "rsd",
    "rss",
    "rtb",
    "s3",
    "s3c",
    "s3f",
    "s3o",
    "s3t",
    "s3v",
    "sar",
    "sc",
    "scar",
    "sch",
    "schm",
    "sd",
    "sdb",
    "sdbv2",
    "sdms",
    "sec",
    "secag",
    "securityir",
    "ses",
    "ses2",
    "sfn",
    "sg",
    "sgnd",
    "shld",
    "shub",
    "slk",
    "sm",
    "smc",
    "sme",
    "smfs",
    "smgs",
    "smjr",
    "smm",
    "smr",
    "smsap",
    "smsv",
    "smtsr",
    "snow",
    "sns",
    "social",
    "sp",
    "sq",
    "sqs",
    "ssm",
    "ssmg",
    "ssmi",
    "ssmqs",
    "sso",
    "ssoadmn",
    "ssooidc",
    "ssw",
    "sts",
    "sup",
    "supaz",
    "supch",
    "sust",
    "swf",
    "ta",
    "tfr",
    "tidb",
    "tnb",
    "trn",
    "trs",
    "tsa",
    "tsq",
    "tsw",
    "txt",
    "unc",
    "uno",
    "uxc",
    "vid",
    "vpcl",
    "waf",
    "waf2",
    "wafr",
    "wat",
    "wd",
    "wic",
    "wks",
    "wksi",
    "wm",
    "wmmf",
    "wsdm",
    "wstc",
    "wsw",
    "xr",
];

/// The nouns of other modules' `Remove-` cmdlets that start like a cloud prefix.
///
/// None of them is AWS's. They are:
/// - SMB shares;
/// - DSC configurations;
/// - Remote Desktop collections and servers;
/// - assigned access;
/// - OS configuration;
/// - Exchange organization relationships and virtual directories;
/// - security and session settings;
/// - this computer and its local users and groups;
/// - WMI objects;
/// - Active Directory computers, claims, access policies and service
///   accounts;
/// - certificate enrollment;
/// - ODBC data sources;
/// - storage masking sets;
/// - the secrets of a local vault;
/// - provisioned Appx packages;
/// - `VMware`'s CD drives, customization specs and ESX depots;
/// - Reporting Services' catalog;
/// - a file's content (`Clear-Content`);
/// - scheduled tasks and jobs (`Unregister-ScheduledTask`);
/// - a smart card's device log (`Clear-PcsvDeviceLog`).
pub(super) const NOT_CLOUD_NOUNS: &[&str] = &[
    "smb",
    "dscconfiguration",
    "rdsession",
    "rdserver",
    "assignedaccess",
    "osconfig",
    "organization",
    "secur",
    "session",
    "computer",
    "localuser",
    "localgroup",
    "wmiobject",
    "adcomputer",
    "adclaim",
    "adcentralaccess",
    "adserviceaccount",
    "certificate",
    "odbcdsn",
    "maskingset",
    "secret",
    "provisionedappx",
    "ecpvirtualdirectory",
    "cddrive",
    "oscustomizationspec",
    "esx",
    "rscatalogitem",
    "rsrestcatalogitem",
    "content",
    "scheduled",
    "pcsvdevice",
];

#[cfg(test)]
mod tests {
    use super::{AWS_DESTROYS, AZURE_KEEPS, ENTRA_KEEPS};

    /// Checks that [`AWS_DESTROYS`] is sorted with one row to a key.
    ///
    /// It is searched by halves, so it must be sorted. Each key is a lower-case
    /// `verb-noun` key, as a cmdlet's is.
    #[test]
    fn aws_destroys_is_sorted_by_key() {
        assert!(AWS_DESTROYS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for (key, _) in AWS_DESTROYS {
            assert_eq!(*key, key.to_ascii_lowercase(), "{key}");
            assert!(
                key.split_once('-')
                    .is_some_and(|(verb, noun)| !verb.is_empty()
                        && !noun.is_empty()
                        && !noun.contains('-')),
                "{key}"
            );
        }
    }

    /// Checks that the lists of nouns that keep their data are lower case.
    ///
    /// They are of a `Clear-` or `Reset-` verb, with one row to a noun.
    #[test]
    fn keeps_lists_are_lower_case_clears_and_resets() {
        for list in [AZURE_KEEPS, ENTRA_KEEPS] {
            assert!(list.windows(2).all(|pair| pair[0] < pair[1]));
            for (verb, noun) in list {
                assert!(matches!(*verb, "clear" | "reset"), "{verb}");
                assert_eq!(*noun, noun.to_ascii_lowercase(), "{noun}");
            }
        }
    }
}
