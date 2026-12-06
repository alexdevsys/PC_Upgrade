//! Simulated startup entries, scheduled tasks and services (PLAN phase 5).
//! A mix of items the knowledge base knows, unknown third-party ones, hidden
//! tasks, a per-user service and an access-denied configuration.

use pcu_core::inventory::{
    Listing, ScheduledTask, ServiceInfo, ServiceState, StartKind, StartupItem, StartupLocation, StartupState,
    TaskState, TriggerKind, fill_dependents, image_from_command,
};

#[derive(Debug, Clone, Default)]
pub struct FakeInventory {
    pub startup: Listing<StartupItem>,
    pub tasks: Listing<ScheduledTask>,
    pub services: Listing<ServiceInfo>,
}

fn run(location: StartupLocation, name: &str, command: &str, enabled: bool) -> StartupItem {
    StartupItem {
        location,
        name: name.into(),
        command: command.into(),
        image: image_from_command(command),
        state: if enabled { StartupState::Enabled } else { StartupState::Disabled },
    }
}

fn task(path: &str, enabled: bool, hidden: bool, triggers: &[TriggerKind], action: &str, user: &str) -> ScheduledTask {
    ScheduledTask {
        path: path.into(),
        enabled,
        state: if enabled { TaskState::Ready } else { TaskState::Disabled },
        hidden,
        author: if path.starts_with(r"\Microsoft\") { "Microsoft Corporation".into() } else { String::new() },
        actions: vec![action.into()],
        triggers: triggers.to_vec(),
        elevated: user == "SYSTEM",
        user: user.into(),
        // 2026-12-01 and 2026-12-07, fixed so screenshots and tests are stable.
        last_run: enabled.then_some(1_796_083_200),
        next_run: enabled.then_some(1_796_601_600),
    }
}

#[allow(clippy::too_many_arguments)]
fn svc(
    name: &str,
    display: &str,
    start: StartKind,
    running: bool,
    pid: u32,
    binary: &str,
    deps: &[&str],
    description: &str,
) -> ServiceInfo {
    ServiceInfo {
        name: name.into(),
        display_name: display.into(),
        description: description.into(),
        start: Some(start),
        state: if running { ServiceState::Running } else { ServiceState::Stopped },
        pid: if running { pid } else { 0 },
        binary_path: binary.into(),
        account: if binary.contains("svchost") { r"NT AUTHORITY\LocalService".into() } else { "LocalSystem".into() },
        dependencies: deps.iter().map(|d| (*d).to_owned()).collect(),
        dependents: Vec::new(),
        per_user: false,
        config_denied: false,
    }
}

const SVCHOST: &str = r"C:\Windows\system32\svchost.exe -k netsvcs -p";

impl FakeInventory {
    pub fn build(gaming: bool) -> Self {
        use StartupLocation as L;
        use TriggerKind as T;
        let mut startup = vec![
            run(
                L::MachineRun { once: false, wow64: false },
                "SecurityHealth",
                r"%windir%\system32\SecurityHealthSystray.exe",
                true,
            ),
            run(
                L::MachineRun { once: false, wow64: false },
                "RtkAudUService",
                r#""C:\Windows\System32\DriverStore\FileRepository\realtek\RtkAudUService64.exe" -background"#,
                true,
            ),
            run(
                L::UserRun { once: false },
                "OneDrive",
                r#""C:\Users\Demo\AppData\Local\Microsoft\OneDrive\OneDrive.exe" /background"#,
                true,
            ),
            run(
                L::UserRun { once: false },
                "MicrosoftEdgeAutoLaunch_5F3A9C0D1E2B",
                r#""C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe" --no-startup-window --win-session-start"#,
                true,
            ),
            run(
                L::UserRun { once: false },
                "Spotify",
                r#""C:\Users\Demo\AppData\Roaming\Spotify\Spotify.exe" --autostart --minimized"#,
                false,
            ),
            run(L::UserFolder, "Demo Notes.lnk", r#""C:\Program Files\Demo Notes\notes.exe" --tray"#, true),
            run(
                L::MachineRun { once: false, wow64: true },
                "DemoVendorUpdater",
                r"C:\Program Files (x86)\Demo Vendor\updater.exe /silent",
                true,
            ),
        ];
        if gaming {
            startup.extend([
                run(L::UserRun { once: false }, "Steam", r#""C:\Program Files (x86)\Steam\steam.exe" -silent"#, true),
                run(L::UserRun { once: false }, "Discord", r"C:\Users\Demo\AppData\Local\Discord\Update.exe --processStart Discord.exe", true),
                run(L::UserRun { once: false }, "EpicGamesLauncher", r#""C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe" -silent"#, true),
                run(L::CommonFolder, "RGB Control.lnk", r#""C:\Program Files\Demo RGB\rgbcontrol.exe""#, true),
            ]);
        } else {
            startup.push(run(
                L::UserRun { once: false },
                "Teams",
                r#""C:\Program Files\WindowsApps\MSTeams\ms-teams.exe" msteams:system-initiated"#,
                true,
            ));
        }

        let mut tasks = vec![
            task(
                r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser",
                true,
                false,
                &[T::Time],
                r"%windir%\system32\compattelrunner.exe",
                "SYSTEM",
            ),
            task(
                r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator",
                true,
                false,
                &[T::Time],
                r"%SystemRoot%\System32\wsqmcons.exe",
                "SYSTEM",
            ),
            task(
                r"\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip",
                true,
                true,
                &[T::Time],
                "(COM)",
                "SYSTEM",
            ),
            task(
                r"\Microsoft\Windows\Defrag\ScheduledDefrag",
                true,
                false,
                &[T::Time],
                r"%windir%\system32\defrag.exe -c -h -o -$",
                "SYSTEM",
            ),
            task(
                r"\Microsoft\Windows\Feedback\Siuf\DmClient",
                true,
                true,
                &[T::Time],
                r"%windir%\system32\dmclient.exe",
                "SYSTEM",
            ),
            task(
                r"\Microsoft\Windows\Windows Defender\Windows Defender Scheduled Scan",
                true,
                false,
                &[T::Time],
                r"C:\ProgramData\Microsoft\Windows Defender\Platform\MpCmdRun.exe Scan -ScheduleJob",
                "SYSTEM",
            ),
            task(
                r"\Microsoft\Windows\SystemRestore\SR",
                true,
                false,
                &[T::Time, T::Boot],
                r"%windir%\system32\rundll32.exe /d srrstr.dll,ExecuteScheduledSPPCreation",
                "SYSTEM",
            ),
            task(
                r"\MicrosoftEdgeUpdateTaskMachineCore{D7C1A2B3}",
                true,
                false,
                &[T::Logon, T::Time],
                r"C:\Program Files (x86)\Microsoft\EdgeUpdate\MicrosoftEdgeUpdate.exe /c",
                "SYSTEM",
            ),
            task(
                r"\DemoVendor\DemoVendorTelemetry",
                true,
                true,
                &[T::Logon],
                r"C:\Program Files (x86)\Demo Vendor\telemetry.exe --upload",
                "Demo",
            ),
            task(
                r"\OneDrive Standalone Update Task-S-1-5-21-1000",
                true,
                false,
                &[T::Time],
                r"C:\Users\Demo\AppData\Local\Microsoft\OneDrive\OneDriveStandaloneUpdater.exe",
                "Demo",
            ),
        ];
        if gaming {
            tasks.push(task(
                r"\GoogleUpdateTaskMachineUA{1B2C3D4E}",
                true,
                false,
                &[T::Time],
                r"C:\Program Files (x86)\Google\Update\GoogleUpdate.exe /ua /installsource scheduler",
                "SYSTEM",
            ));
        }

        let mut services = vec![
            svc(
                "RpcSs",
                "Remote Procedure Call (RPC)",
                StartKind::Auto,
                true,
                900,
                r"C:\Windows\system32\svchost.exe -k rpcss -p",
                &[],
                "The RPCSS service is the Service Control Manager for COM and DCOM servers.",
            ),
            svc(
                "SysMain",
                "SysMain",
                StartKind::Auto,
                true,
                1404,
                r"C:\Windows\system32\svchost.exe -k LocalSystemNetworkRestricted -p",
                &["rpcss"],
                "Maintains and improves system performance over time.",
            ),
            svc(
                "WSearch",
                "Windows Search",
                StartKind::AutoDelayed,
                true,
                5200,
                r"C:\Windows\system32\SearchIndexer.exe /Embedding",
                &["RpcSs"],
                "Provides content indexing, property caching, and search results for files, e-mail, and other content.",
            ),
            svc(
                "Spooler",
                "Print Spooler",
                StartKind::Auto,
                true,
                2400,
                r"C:\Windows\System32\spoolsv.exe",
                &["RPCSS", "http"],
                "This service spools print jobs and handles interaction with the printer.",
            ),
            svc(
                "DiagTrack",
                "Connected User Experiences and Telemetry",
                StartKind::Auto,
                true,
                3100,
                r"C:\Windows\System32\svchost.exe -k utcsvc -p",
                &["RpcSs"],
                "Enables features that support in-application and connected user experiences.",
            ),
            svc(
                "MapsBroker",
                "Downloaded Maps Manager",
                StartKind::AutoDelayed,
                false,
                0,
                r"C:\Windows\System32\svchost.exe -k NetworkService -p",
                &["rpcss"],
                "Windows service for application access to downloaded maps.",
            ),
            svc(
                "wuauserv",
                "Windows Update",
                StartKind::ManualTrigger,
                false,
                0,
                SVCHOST,
                &["rpcss"],
                "Enables the detection, download, and installation of updates for Windows and other programs.",
            ),
            svc(
                "WinDefend",
                "Microsoft Defender Antivirus Service",
                StartKind::Auto,
                true,
                3300,
                r#""C:\ProgramData\Microsoft\Windows Defender\Platform\MsMpEng.exe""#,
                &["RpcSs"],
                "Helps protect users from malware and other potentially unwanted software.",
            ),
            svc(
                "Fax",
                "Fax",
                StartKind::Manual,
                false,
                0,
                r"C:\Windows\system32\fxssvc.exe",
                &["TapiSrv", "RpcSs", "Spooler"],
                "Enables you to send and receive faxes.",
            ),
            svc(
                "XblAuthManager",
                "Xbox Live Auth Manager",
                StartKind::Manual,
                gaming,
                6100,
                SVCHOST,
                &[],
                "Provides authentication and authorization services for interacting with Xbox Live.",
            ),
            svc(
                "DemoVendorSvc",
                "Demo Vendor Update Service",
                StartKind::Auto,
                true,
                6400,
                r#""C:\Program Files (x86)\Demo Vendor\vendorsvc.exe""#,
                &[],
                "",
            ),
        ];
        let mut cdp = svc(
            "CDPUserSvc_4a1b2",
            "Connected Devices Platform User Service_4a1b2",
            StartKind::Auto,
            true,
            7000,
            r"C:\Windows\system32\svchost.exe -k UnistackSvcGroup",
            &[],
            "This user service is used for Connected Devices Platform scenarios.",
        );
        cdp.per_user = true;
        services.push(cdp);
        let mut denied = svc("DemoProtectedSvc", "Demo Protected Service", StartKind::Auto, true, 7100, "", &[], "");
        denied.start = None;
        denied.config_denied = true;
        services.push(denied);
        fill_dependents(&mut services);
        services.sort_by_key(|s| s.display_name.to_lowercase());

        Self {
            startup: Listing { items: startup, inaccessible: 0 },
            tasks: Listing { items: tasks, inaccessible: 2 },
            services: Listing { items: services, inaccessible: 1 },
        }
    }
}
