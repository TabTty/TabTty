using System.ComponentModel;
using System.Text;
using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Provider;
using System.Windows.Automation.Text;
using System.Windows.Automation.Peers;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Threading;
using System.IO;
using System.Security.AccessControl;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    [STAThread]
    private static int Main(string[] args)
    {
        if (args is ["--activation"])
        {
            try { CheckForwardedRequests(); }
            catch (InvalidOperationException error) { Console.Error.WriteLine(error.Message); return 1; }
            Console.WriteLine("PASS activation requests");
            return 0;
        }
        if (args is ["--transfer-window-close", _])
            System.Globalization.CultureInfo.CurrentUICulture = System.Globalization.CultureInfo.GetCultureInfo("de-DE");
        if (args is ["--macro-cloud-provider", var syncRoot])
            return CloudConstantsProvider.Run(syncRoot);
        bool nativeClipboard = args is ["--isolated-clipboard", _];
        bool clipboardFixture = nativeClipboard || args is ["--clipboard-block", _];
        if (nativeClipboard)
        {
            try { PrepareClipboardFixtureStation(); }
            catch (System.ComponentModel.Win32Exception error)
            {
                Console.Error.WriteLine($"NOT RUN native clipboard fixture: {error.Message} ({error.NativeErrorCode}).");
                return 2;
            }
        }
        string settingsDirectory = Directory.CreateTempSubdirectory("TabTty-settings-test-").FullName;
        LocalState.UseTestDirectory(settingsDirectory);
        MacroTrust.UseTestStore();
        if (args is not ["--profile-trust" or "--macro-profile-connect" or "--post-connection-macro" or "--tab-decisions"])
            AcceptFixtureProfileReviews();
        string settingsPath = Path.Combine(settingsDirectory, "settings.json");
        if (args is ["--settings-draft"])
            File.WriteAllText(settingsPath, """
                {
                  "schemaVersion": 1,
                  "requiredFeatures": [],
                  "language": "en",
                  "theme": "light",
                  "bell": "visual",
                  "defaultTerminalFont": { "family": "Consolas", "sizePoints": 12, "futureFont": 1 },
                  "defaultRetainedRows": 5000,
                  "keyboardShortcuts": { "futureShortcut": { "key": "F7" } },
                  "futureSettings": { "enabled": true },
                  "tabFocusKey": "F8",
                  "logNameIncludeDate": false,
                  "logNameIncludeTime": true,
                  "logNameIncludeMicroseconds": true,
                  "logNameIncludeSequence": false
                }
                """);
        var settingsFixture = args is ["--file-editors"] ? new FilePublicationFixture() : null;
        var profileFixture = args is ["--file-editors" or "--credential-profile-write"] ? new FilePublicationFixture() : null;
        var otherStoreFixture = args is ["--store-publication-faults"] ? new FilePublicationFixture() : null;
        var vaultFaults = args is ["--vault-file-faults"] ? new VaultFileFaultFixture() : null;
        bool standaloneVault = args is ["--vault-last-editor"];
        bool missingMasterBackup = args is ["--vault-last-window-unverified"];
        var masterFixture = standaloneVault || missingMasterBackup || args is ["--vault-last-window"]
            ? new FilePublicationFixture() : null;
#pragma warning disable WPF0001 // Match the application's startup theme before creating test windows.
        var application = new App(settingsPath, settingsFixture is null ? null : settingsFixture.Issue,
            masterFixture is null ? null : masterFixture.Issue, profileFixture is null ? null : profileFixture.Issue,
            vaultFaults?.Hooks, otherStoreFixture is null ? null : otherStoreFixture.Issue,
            profileFixture is null ? null : profileFixture.Validate)
            { ShutdownMode = ShutdownMode.OnExplicitShutdown, ThemeMode = ThemeMode.System };
#pragma warning restore WPF0001
        try
        {
            if (args is ["--render-check"])
            {
                RequireDesktopInput();
                CheckTailAfterEviction();
                RunScenario(application.Dispatcher, CheckAsciiDrawing);
                TerminalRowReuse();
                RunScenario(application.Dispatcher, () => CheckTabRestoreAsync(settingsDirectory));
                Console.WriteLine("PASS terminal rendering");
                return 0;
            }
            if (args is ["--maintenance"])
            {
                CheckMaintenancePersistence(application, settingsDirectory);
                RunScenario(application.Dispatcher, () => SettingsSwitchLanguageAndThemeInOpenWindows(application));
                Console.WriteLine("PASS MaintenanceTabInBothLanguages");
                return 0;
            }
            if (args is ["--session-error-localization"])
            {
                RunScenario(application.Dispatcher, () => CheckSessionErrorLocalizationAsync(application, settingsDirectory));
                Console.WriteLine("PASS recording and protocol errors in English and Japanese");
                return 0;
            }
            if (args is ["--serial-profile-error"])
            {
                RunScenario(application.Dispatcher, () => CheckSerialProfileErrorAsync(application, settingsDirectory));
                Console.WriteLine("PASS serial status, key, mouse and paste in English and Japanese");
                return 0;
            }
            if (args is ["--maximized-work-area"])
            {
                RunScenario(application.Dispatcher, () => CheckMaximizedWorkAreaAsync(application));
                Console.WriteLine("PASS MaximizedWorkArea");
                return 0;
            }
            if (args is ["--popup-appearance"])
            {
                RunScenario(application.Dispatcher, () => CheckPopupAppearanceAsync(application));
                Console.WriteLine("PASS PopupAppearance");
                return 0;
            }
            if (args is ["--notice-stack"])
            {
                RunScenario(application.Dispatcher, () => CheckNoticeStackAsync(application, settingsDirectory));
                Console.WriteLine("PASS NoticeStack");
                return 0;
            }
            if (args is ["--credential-notices"])
            {
                RunScenario(application.Dispatcher, () => CheckSavedCredentialNotificationsAsync(settingsDirectory));
                Console.WriteLine("PASS SavedCredentialNotifications");
                return 0;
            }
            if (args is ["--tab-decisions"])
            {
                RunScenario(application.Dispatcher, () => CheckTabDecisionsAsync(application, settingsDirectory));
                Console.WriteLine("PASS TabDecisions");
                return 0;
            }
            if (args is ["--dispatcher-scenarios"])
            {
                CheckDispatcherScenarios(application.Dispatcher);
                Console.WriteLine("PASS DispatcherScenarios");
                return 0;
            }
            if (args is ["--settings-draft"])
            {
                RunScenario(application.Dispatcher, () => CheckSettingsDraftAsync(application, settingsPath));
                Console.WriteLine("PASS SettingsDraft");
                return 0;
            }
            if (args is ["--credential-profile-write"])
            {
                RunScenario(application.Dispatcher, () => CheckCredentialProfileWriteAsync(application, settingsDirectory, profileFixture!));
                Console.WriteLine("PASS CredentialProfileWrite");
                return 0;
            }
            if (args is ["--terminal-search-moves"])
            {
                RunScenario(application.Dispatcher, CheckTerminalSearchMovesAsync);
                Console.WriteLine("PASS TerminalSearchMoves");
                return 0;
            }
            if (args is ["--tab-wheel-remainders"])
            {
                WheelRemaindersBelongToEachTabGroup();
                Console.WriteLine("PASS WheelRemaindersBelongToEachTabGroup");
                return 0;
            }
            if (otherStoreFixture is not null)
            {
                RunScenario(application.Dispatcher, async () =>
                {
                    var owner = new MainWindow(application);
                    owner.Show();
                    await CheckHighlightAndHostTrustPublicationAsync(application, owner, otherStoreFixture);
                });
                return 0;
            }
            if (vaultFaults is not null)
            {
                RunScenario(application.Dispatcher, () =>
                    CheckVaultFilesAsync(application, settingsDirectory, vaultFaults));
                return 0;
            }
            if (masterFixture is not null)
            {
                CheckLastWindowDuringMasterPublication(application, settingsDirectory, masterFixture,
                    standaloneVault, missingMasterBackup);
                return 0;
            }
            if (clipboardFixture)
            {
                RunScenario(application.Dispatcher, () =>
                    CheckClipboardAndSftpAsync(application, settingsDirectory, int.Parse(args[1]), nativeClipboard));
                Console.WriteLine(nativeClipboard ? "PASS IsolatedNativeClipboardAndSftp" : "PASS ClipboardBlockAndSftp");
                return 0;
            }
            if (args is ["--visual-check", var check])
            {
                switch (check)
                {
                    case "terminal": TerminalSurfaceRendersItsCellSnapshot(); break;
                    case "terminal-text": CheckTerminalText(); break;
                    case "terminal-focus": SwitchingTerminalTabsRestoresInputFocus(); break;
                    case "terminal-ime": TerminalCompositionIgnoresRemoteCursorVisibility(); break;
                    case "menu": MainMenuOpensAndReusesManagementTabs(application); break;
                    case "management-pages": ManagementPagesShareResponsiveLayout(application); break;
                    case "authentication": AuthenticationDialogsIdentifyTheRecipient(application); break;
                    case "keyboard": MainMenuAcceptsKeyboardCommands(); break;
                    case "menu-pointer": MainMenuOpensNestedSubmenusWithMouse(); break;
                    case "caption-menu-drag": CheckCaptionMenuDrag(application); break;
                    case "tab-scroll": TabStripOverflowButtons(application); break;
                    case "tab-preview": CheckTabPreviewLayout(application); break;
                    case "tab-click": CheckTabHeaderClicks(application); break;
                    case "active-window-header": CheckActiveWindowHeader(application); break;
                    case "desktop": RequireDesktopInput(); break;
                    default: throw new ArgumentException("Unknown visual check.", nameof(args));
                }
                Console.WriteLine($"PASS {check}");
                return 0;
            }
            if (args is ["--background-memory", var count, var memoryReport] &&
                int.TryParse(count, out int receivers) && receivers is >= 1 and <= 6)
            {
                RunScenario(application.Dispatcher, () =>
                    BackgroundReceiveMemory(settingsDirectory, receivers, memoryReport));
                return 0;
            }
            if (args is ["--recording-comparison", "off" or "utf-16le" or "utf-8", var cycle, var comparison])
            {
                RunScenario(application.Dispatcher, () =>
                    RecordingComparison(settingsDirectory, args[1], cycle, comparison));
                return 0;
            }
            if (args is ["--architecture-workload", var port, var seconds, var report] &&
                int.TryParse(port, out int fixturePort) && int.TryParse(seconds, out int duration) &&
                duration is >= 3 and <= 1800)
            {
                RunScenario(application.Dispatcher, () =>
                    ArchitectureWorkload(application, settingsDirectory, fixturePort, duration, report));
                return 0;
            }
            if (args.SequenceEqual(["--file-operations"]))
            {
                CheckFileOperations(settingsDirectory).GetAwaiter().GetResult();
                return 0;
            }
            if (args is ["--visual-bell" or "--native-utf8-baseline" or "--disconnected-tabs" or "--terminal-tab-close" or "--broadcast-splits" or
                "--telnet-profile-addresses" or "--tab-interactions" or "--profile-editor-heading" or "--profile-log-collision" or "--macro-profile-connect" or
                    "--macro-launch" or "--macro-network" or "--macro-cloud" or "--profile-trust" or "--vault-first-use" or "--vault-rename" or
                    "--post-connection-macro" or "--post-connection-editor"] or
                ["--transfer-window-close" or "--fullscreen-vim" or "--overload-controls" or "--sftp-batch" or "--transfer-followups" or "--mixed-network-profiles" or "--ssh-reconnect-output", _] or
                ["--ssh-profile-dialogs", _, _] or
                ["--macro-reset-relaunch", _, _])
            {
                RunScenario(application.Dispatcher, () => args[0] switch
                {
                    "--visual-bell" => TerminalBellFlashesTheWholeStatusBar(settingsDirectory),
                    "--native-utf8-baseline" => TerminalReceivesWhilePresentationIsPaused(verifyNativeResidency: true),
                    "--telnet-profile-addresses" => CheckTelnetProfileAddresses(),
                    "--ssh-profile-dialogs" => CheckSshProfileDialogs(application, settingsDirectory, int.Parse(args[1]), args[2]),
                    "--ssh-reconnect-output" => CheckSshReconnectOutputAsync(settingsDirectory, int.Parse(args[1])),
                    "--mixed-network-profiles" => CheckMixedNetworkProfiles(application, settingsDirectory, int.Parse(args[1])),
                    "--disconnected-tabs" => DisconnectedTabsRespectSettingsAndBulkClose(application, settingsPath),
                    "--terminal-tab-close" => CheckTerminalClosure(application, settingsDirectory),
                    "--profile-editor-heading" => CheckProfileEditorHeadingAsync(application, settingsDirectory),
                    "--profile-log-collision" => ProfileLogCollisionAsync(application, settingsDirectory),
                    "--broadcast-splits" => BroadcastAndSplitViews(application, settingsDirectory),
                    "--tab-interactions" => CheckTabInteractions(application, settingsDirectory),
                    "--macro-launch" => MacroLaunchAndDialog(application, settingsDirectory),
                    "--macro-reset-relaunch" => CheckMacroResetRelaunch(application, args[1], args[2]),
                    "--macro-network" => SharedConstantsNetworkAsync(application, settingsDirectory),
                    "--macro-cloud" => SharedConstantsCloudAsync(application, settingsDirectory),
                    "--profile-trust" => CheckProfileTrustAsync(application, settingsDirectory),
                    "--macro-profile-connect" => CheckMacroProfileConnectionsAsync(application, settingsDirectory),
                    "--post-connection-macro" => CheckPostConnectionMacroAsync(application, settingsDirectory),
                    "--post-connection-editor" => CheckPostConnectionEditorAsync(application, settingsDirectory),
                    "--vault-first-use" => CheckVaultFirstUseAsync(application, settingsDirectory),
                    "--vault-rename" => CheckVaultRenameAsync(application, settingsDirectory),
                    "--fullscreen-vim" => CheckFullScreenApplicationAsync(application, settingsDirectory, args[1]),
                    "--overload-controls" => CheckOverloadControlsAsync(application, settingsDirectory, args[1]),
                    "--sftp-batch" => SftpBatchCopiesFolderTrees(int.Parse(args[1]), settingsDirectory),
                    "--transfer-followups" => CheckTransferFollowupsAsync(settingsDirectory, int.Parse(args[1])),
                    _ => CheckTransferWindowClose(settingsDirectory, int.Parse(args[1])),
                });
                Console.WriteLine($"PASS {args[0]}");
                return 0;
            }
            if (args.SequenceEqual(["--ai-collaboration"]))
            {
                RunAiCollaboration();
                return 0;
            }
            if (args.SequenceEqual(["--file-editors"]))
            {
                RunScenario(application.Dispatcher, async () =>
                {
                    await CheckProfileEditorHeadingAsync(application, settingsDirectory);
                    Console.WriteLine("PASS CheckProfileEditorHeading");
                    await EditorKeepsSavedRevisionAndRestoresDraft(application);
                    Console.WriteLine("PASS EditorKeepsSavedRevisionAndRestoresDraft");
                    await CheckFileEditors(application, settingsDirectory, settingsFixture!, profileFixture!);
                });
                return 0;
            }
            CheckFileOperations(settingsDirectory).GetAwaiter().GetResult();
            CheckTransferNamePatterns();
            Console.WriteLine("PASS TransferNamePatterns");
            CheckTerminalText();
            SplitReservationsFollowLiveBranches();
            Console.WriteLine("PASS SplitReservationsFollowLiveBranches");
            bool visualChecksPassed = true;
            RunVisualCheck(nameof(TerminalSurfaceRendersItsCellSnapshot), TerminalSurfaceRendersItsCellSnapshot);
            RunScenario(application.Dispatcher, async () =>
            {
                await CheckManagementStatusBarAsync();
                Console.WriteLine("PASS ManagementStatusBarKeepsLayout");
                await HighlightWaitsForIdleOrViewportChange();
                Console.WriteLine("PASS HighlightWaitsForIdleOrViewportChange");
                await TerminalBellFlashesTheWholeStatusBar(settingsDirectory);
                Console.WriteLine("PASS TerminalBellFlashesTheWholeStatusBar");
            });
            ProfileEditorKeepsUnchangedOptionsAndEditsTypedFields(application);
            Console.WriteLine("PASS ProfileEditorKeepsUnchangedOptionsAndEditsTypedFields");
            AuthenticationDialogsIdentifyTheRecipient(application);
            Console.WriteLine("PASS AuthenticationDialogsIdentifyTheRecipient");
            WindowPlacementKeepsNormalBoundsInsideChangedWorkAreas();
            Console.WriteLine("PASS WindowPlacementKeepsNormalBoundsInsideChangedWorkAreas");
            RunScenario(application.Dispatcher, () => CheckMaximizedWorkAreaAsync(application));
            Console.WriteLine("PASS MaximizedWorkArea");
            ProfileLocationUsesTheStoredSpelling();
            Console.WriteLine("PASS ProfileLocationUsesTheStoredSpelling");
            StoreRecoveryPreservesTheOriginalAndValidatesTheBackup();
            Console.WriteLine("PASS StoreRecoveryPreservesTheOriginalAndValidatesTheBackup");
            MissingTerminalFontUsesAnInstalledFixedPitchFallback();
            Console.WriteLine("PASS MissingTerminalFontUsesAnInstalledFixedPitchFallback");
            Task.Run(() => VaultUnlockWaitersShareOneInteraction(settingsDirectory)).GetAwaiter().GetResult();
            Console.WriteLine("PASS VaultUnlockWaitersShareOneInteraction");
            var macroFrame = new DispatcherFrame();
            Task macroTest = application.Dispatcher.InvokeAsync(() => MacroLaunchAndDialog(application, settingsDirectory)).Task.Unwrap();
            _ = macroTest.ContinueWith(_ => macroFrame.Continue = false, TaskScheduler.Default);
            Dispatcher.PushFrame(macroFrame);
            macroTest.GetAwaiter().GetResult();
            Console.WriteLine("PASS MacroLaunchAndDialog");
            RunScenario(application.Dispatcher, TerminalSendsSpacesAndSwitchesTabsAfterDisconnect);
            Console.WriteLine("PASS TerminalSendsSpacesAndSwitchesTabsAfterDisconnect");
            RunScenario(application.Dispatcher, () => TerminalReceivesWhilePresentationIsPaused(verifyNativeResidency: false));
            Console.WriteLine("PASS TerminalReceivesWhilePresentationIsPaused");

            {
                RunScenario(application.Dispatcher, () => TerminalReceivesWhilePresentationIsPaused(verifyNativeResidency: true));
                Console.WriteLine("PASS NativeTerminalReceivesWhilePresentationIsPaused");
            }
            RunVisualCheck(nameof(MainMenuOpensAndReusesManagementTabs), () => MainMenuOpensAndReusesManagementTabs(application));
            RunVisualCheck(nameof(MainMenuAcceptsKeyboardCommands), MainMenuAcceptsKeyboardCommands);
            ManagementPagesShareResponsiveLayout(application);
            Console.WriteLine("PASS ManagementPagesShareResponsiveLayout");
            RunScenario(application.Dispatcher, () => DisconnectedTabsRespectSettingsAndBulkClose(application, settingsPath));
            Console.WriteLine("PASS DisconnectedTabsRespectSettingsAndBulkClose");
            RunScenario(application.Dispatcher, () => CheckTerminalClosure(application, settingsDirectory));
            Console.WriteLine("PASS CheckTerminalTabClose");
            RunScenario(application.Dispatcher, () => BroadcastAndSplitViews(application, settingsDirectory));
            Console.WriteLine("PASS BroadcastAndSplitViews");
            RunAiCollaboration();
            RunScenario(application.Dispatcher, () => SettingsSwitchLanguageAndThemeInOpenWindows(application));
            Console.WriteLine("PASS SettingsSwitchLanguageAndThemeInOpenWindows");
            RunScenario(application.Dispatcher, () => EditorKeepsSavedRevisionAndRestoresDraft(application));
            Console.WriteLine("PASS EditorKeepsSavedRevisionAndRestoresDraft");
            MessageBoxesUseTheApplicationThemeAndSafeDefault(application);
            Console.WriteLine("PASS MessageBoxesUseTheApplicationThemeAndSafeDefault");
            if (Environment.GetEnvironmentVariable("TABTTY_INTEROP_SFTP") is not null &&
                int.TryParse(Environment.GetEnvironmentVariable("TABTTY_INTEROP_SSH_PORT"), out int sshPort))
            {
                RunScenario(application.Dispatcher, async () =>
                {
                    await SftpBatchCopiesFolderTrees(sshPort, settingsDirectory);
                    Console.WriteLine("PASS SftpBatchCopiesFolderTrees");
                    await CheckTransferWindowClose(settingsDirectory, sshPort);
                });
                Console.WriteLine("PASS CheckTransferWindowClose");
            }
            return visualChecksPassed ? 0 : 1;

            void RunVisualCheck(string name, Action check)
            {
                try
                {
                    check();
                    Console.WriteLine($"PASS {name}");
                }
                catch (DesktopInputUnavailableException exception)
                {
                    Console.WriteLine($"NOT RUN {name}: {exception.Message}");
                }
                catch (InvalidOperationException exception)
                {
                    visualChecksPassed = false;
                    Console.Error.WriteLine($"FAIL {name}: {exception.Message}");
                }
            }
        }
        catch (DesktopInputUnavailableException exception)
        {
            Console.WriteLine($"NOT RUN: {exception.Message}");
            return 2;
        }
        catch (Exception exception)
        {
            Console.Error.WriteLine(exception);
            return 1;
        }
        finally
        {
            application.Shutdown();
            Directory.Delete(settingsDirectory, recursive: true);
        }

        void RunAiCollaboration()
        {
            RunScenario(application.Dispatcher, () => AiSharesAnExistingTerminal(application, settingsDirectory));
            Console.WriteLine("PASS AiSharesAnExistingTerminal");
            RunScenario(application.Dispatcher, () => CheckAiHighlightCoverageAsync(application, settingsDirectory));
            Console.WriteLine("PASS AiHighlightCoverage");
            RunScenario(application.Dispatcher, () => CheckAiPasteFailureDispositionAsync(application, settingsDirectory));
            RunScenario(application.Dispatcher, () => CheckAiMouseReleaseAsync(application, settingsDirectory));
            Console.WriteLine("PASS AiPasteFailureDisposition");
            RunScenario(application.Dispatcher, () => CheckAiQueuedPasteTakeoverAsync(application, settingsDirectory));
            Console.WriteLine("PASS AiQueuedPasteTakeover");
            RunScenario(application.Dispatcher, () => CheckAiPasteTakeoverDeliveryAsync(application, settingsDirectory));
            Console.WriteLine("PASS AiPasteTakeoverDelivery");
        }
    }

    private static void RunScenario(Dispatcher dispatcher, Func<Task> scenario)
    {
        dispatcher.VerifyAccess();
        var frame = new DispatcherFrame();
        Task run = dispatcher.InvokeAsync(scenario).Task.Unwrap();
        _ = run.ContinueWith(_ => frame.Continue = false, TaskScheduler.Default);
        Dispatcher.PushFrame(frame);
        run.GetAwaiter().GetResult();
    }

    private static void CheckDispatcherScenarios(Dispatcher dispatcher)
    {
        var expected = new InvalidOperationException("Fixture failure after await.");
        bool visited = false;
        RunScenario(dispatcher, async () =>
        {
            await Dispatcher.Yield(DispatcherPriority.Background);
            dispatcher.VerifyAccess();
            visited = true;
        });
        if (!visited) throw new InvalidOperationException("The runner returned before the scenario completed.");

        try
        {
            RunScenario(dispatcher, async () =>
            {
                await Task.Yield();
                throw expected;
            });
            throw new InvalidOperationException("The runner did not propagate the scenario failure.");
        }
        catch (InvalidOperationException error) when (ReferenceEquals(error, expected)) { }

        using var cancellation = new CancellationTokenSource();
        cancellation.Cancel();
        try
        {
            RunScenario(dispatcher, () => Task.FromCanceled(cancellation.Token));
            throw new InvalidOperationException("The runner did not propagate cancellation.");
        }
        catch (OperationCanceledException error) when (error.CancellationToken == cancellation.Token) { }
    }

    private static async Task CheckSettingsDraftAsync(App app, string path)
    {
        app.ReadSavedSettings();
        if (app.LogDefaults != RecordingDefaults.BuiltIn)
            throw new InvalidOperationException("Unrecognized fields changed the default recording templates.");
        byte[] before = await File.ReadAllBytesAsync(path);
        int revision = app.SettingsRevision;
        try
        {
            await app.SaveSettingsAsync(revision, new(Theme: "dark", FontSize: 90));
            throw new Exception("The invalid font size was accepted.");
        }
        catch (InvalidDataException) { }
        byte[] afterInvalid = await File.ReadAllBytesAsync(path);
        if (app.ThemeChoice != "light" || !before.AsSpan().SequenceEqual(afterInvalid))
            throw new InvalidOperationException("An invalid draft applied one of its edits.");

        await app.SaveSettingsAsync(revision, new(Theme: "dark"));
        byte[] saved = await File.ReadAllBytesAsync(path);
        using (var settings = System.Text.Json.JsonDocument.Parse(saved))
        {
            var root = settings.RootElement;
            var shortcuts = root.GetProperty("keyboardShortcuts");
            if (shortcuts.TryGetProperty("Copy", out _) || app.Shortcuts[ShortcutAction.Copy] != "Ctrl+Shift+C" ||
                !shortcuts.TryGetProperty("futureShortcut", out _) ||
                root.GetProperty("defaultTerminalFont").GetProperty("futureFont").GetInt32() != 1 ||
                !root.GetProperty("futureSettings").GetProperty("enabled").GetBoolean() ||
                root.GetProperty("logNameIncludeDate").GetBoolean() ||
                !root.GetProperty("logNameIncludeTime").GetBoolean() ||
                !root.GetProperty("logNameIncludeMicroseconds").GetBoolean() ||
                root.GetProperty("logNameIncludeSequence").GetBoolean() ||
                root.TryGetProperty("defaultLogFilenameTemplate", out _) ||
                root.TryGetProperty("defaultMacroLogFilenameTemplate", out _))
                throw new InvalidOperationException("An unrelated save lost unknown settings or changed an omitted shortcut.");
        }

        try
        {
            await app.SaveSettingsAsync(revision, new(Theme: "system"));
            throw new Exception("The old revision was accepted.");
        }
        catch (InvalidOperationException) { }
        byte[] afterStale = await File.ReadAllBytesAsync(path);
        if (app.ThemeChoice != "dark" || !saved.AsSpan().SequenceEqual(afterStale))
            throw new InvalidOperationException("An older draft changed the verified settings.");

        await app.SaveSettingsAsync(app.SettingsRevision,
            new(Shortcuts: new Dictionary<ShortcutAction, string?> { [ShortcutAction.Copy] = null }));
        using var disabled = System.Text.Json.JsonDocument.Parse(await File.ReadAllBytesAsync(path));
        var persisted = disabled.RootElement.GetProperty("keyboardShortcuts");
        if (app.Shortcuts[ShortcutAction.Copy] is not null ||
            disabled.RootElement.GetProperty("tabFocusKey").GetString() != "F8" ||
            persisted.GetProperty("Copy").ValueKind != System.Text.Json.JsonValueKind.Null ||
            !persisted.TryGetProperty("futureShortcut", out _))
            throw new InvalidOperationException("Explicitly disabling Copy was not preserved independently.");

        LocalState.Change(state =>
        {
            state["registrations"] = 1;
            state["profileTrust"] = 2;
            state["selectedVaultPath"] = 3;
        });
        LocalState.Change(state => state["lastWindow"] = null);
        var state = LocalState.Read();
        if (state["registrations"]?.GetValue<int>() != 1 || state["profileTrust"]?.GetValue<int>() != 2 ||
            state["selectedVaultPath"]?.GetValue<int>() != 3 || app.VaultPath != App.DefaultVaultPath)
            throw new InvalidOperationException("Unrecognized local state was interpreted or removed.");
    }

    private static async Task SftpBatchCopiesFolderTrees(int port, string root)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(25));
        CancellationToken token = deadline.Token;
        string profile = Path.Combine(root, "transfer.ttty");
        await ConnectionProfile.CreateSsh("SFTP", "127.0.0.1", "tabtty-sftp", port).SaveNewAsync(profile);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        await using var session = await TerminalSession.ConnectAsync(profile, token, interaction);
        using var client = await session.OpenFileTransferAsync(token);
        var files = new TransferFiles(client, session.FileTransferWait);
        string source = Path.Combine(root, "upload");
        string target = Path.Combine(root, "download");
        Directory.CreateDirectory(Path.Combine(source, "tree", "empty"));
        var mergeDirectory = Directory.CreateDirectory(Path.Combine(target, "tree"));
        string originalAcl = mergeDirectory.GetAccessControl().GetSecurityDescriptorSddlForm(AccessControlSections.Access);
        byte[] expected = Enumerable.Range(0, 70_001).Select(value => (byte)value).ToArray();
        string sourceFile = Path.Combine(source, "tree", "試験.bin");
        await File.WriteAllBytesAsync(sourceFile, expected, token);
        DateTimeOffset sourceModified = DateTimeOffset.FromUnixTimeSeconds(1_650_000_000);
        File.SetLastWriteTimeUtc(sourceFile, sourceModified.UtcDateTime);
        File.SetLastAccessTimeUtc(sourceFile, sourceModified.AddDays(7).UtcDateTime);
        await File.WriteAllTextAsync(Path.Combine(target, "tree", "unrelated.txt"), "keep", token);
        await File.WriteAllTextAsync(Path.Combine(target, "tree", "試験.bin"), "replace", token);
        TransferPath upload = await files.ResolveAsync(false, source, null, token);
        TransferPath download = await files.ResolveAsync(false, target, null, token);
        TransferPath remote = await files.ResolveAsync(true, ".", null, token);
        var owner = new FileOperationOwnership();
        var operations = new FileOperations(files, owner, token);
        var results = new List<string>();
        operations.Changed += update => { if (update is FileOperationUpdate.Entry entry) results.Add(entry.Reason); };
        int approvals = 0;
        int irreversibleWarnings = 0;
        ValueTask<TransferChoice> Approve(TransferItem incoming, TransferPath _, TransferAttributes existing)
        {
            if (incoming.Attributes.Size != expected.Length || existing.Size != 7)
                throw new InvalidOperationException("The overwrite prompt did not receive both file sizes.");
            approvals++;
            return ValueTask.FromResult(TransferChoice.Overwrite);
        }
        ValueTask<TransferChoice> Confirm(TransferQuestion question)
        {
            if (question.Kind != TransferQuestionKind.Irreversible) return Approve(question.Source!, question.Path, question.Existing!);
            irreversibleWarnings++;
            return ValueTask.FromResult(TransferChoice.Overwrite);
        }
        string uploaded = await operations.Copy(await files.ListAsync(upload, token), remote, Confirm)!;
        var remoteTimes = await client.StatAsync(client.EncodePath("/home/tree/試験.bin"), token);
        if (remoteTimes?.Modified != sourceModified || remoteTimes?.Accessed != sourceModified)
            throw new InvalidOperationException("An upload must publish only its source modification time.");
        string downloaded = await operations.Copy(await files.ListAsync(remote, token), download, Confirm)!;
        if (uploaded != "TransferFinished" || downloaded != "TransferFinished")
            throw new InvalidOperationException($"{uploaded}, {downloaded}");
        byte[] actual = await File.ReadAllBytesAsync(Path.Combine(target, "tree", "試験.bin"), token);
        if (!actual.SequenceEqual(expected) || approvals != 1 || irreversibleWarnings != 1 || operations.CanUndo ||
            File.ReadAllText(Path.Combine(target, "tree", "試験.bin") + ":Zone.Identifier") != "[ZoneTransfer]\r\nZoneId=3\r\n" ||
            !Directory.Exists(Path.Combine(target, "tree", "empty")) ||
            !PrivateWindowsFile.HasPrivateAccess(new DirectoryInfo(Path.Combine(target, "tree", "empty"))) ||
            mergeDirectory.GetAccessControl().GetSecurityDescriptorSddlForm(AccessControlSections.Access) != originalAcl ||
            !File.Exists(Path.Combine(target, "tree", "unrelated.txt")) || results.Any(key => key.StartsWith("Sftp", StringComparison.Ordinal)))
            throw new InvalidOperationException("The SFTP batch did not preserve file bytes, the empty directory, and unrelated content. " + string.Join(", ", results));

        string recycleFixture = Path.Combine(source, "recycle-fixture.txt");
        await File.WriteAllTextAsync(recycleFixture, "synthetic fixture", token);
        TransferItem localFile = (await files.ListAsync(upload, token)).Single(item => item.Label == "recycle-fixture.txt");
        CheckStatus(await operations.Delete(upload, [localFile], question =>
            ValueTask.FromResult(question.Kind == TransferQuestionKind.Delete ? TransferChoice.Overwrite : TransferChoice.Skip))!);
        if (File.Exists(recycleFixture) || operations.Results is not [{ Reason: "TransferDeleted" }])
            throw new InvalidOperationException("Windows recycling did not remove the synthetic file.");

        CheckStatus(await operations.Create(upload, "local-folder")!);
        var folder = (await files.ListAsync(upload, token)).Single(item => item.Label == "local-folder");
        CheckStatus(await operations.Rename(upload, folder, "renamed-folder")!);
        if (Directory.Exists(Path.Combine(source, "local-folder")) || !Directory.Exists(Path.Combine(source, "renamed-folder")))
            throw new InvalidOperationException("The local folder rename was not applied.");
        CheckStatus(await operations.Create(remote, "remote-folder")!);
        var remoteEntries = await files.ListAsync(remote, token);
        var remoteFolder = remoteEntries.Single(item => item.Label == "remote-folder");
        var remoteTree = remoteEntries.Single(item => item.Label == "tree");
        var remoteFile = (await files.ListAsync(remoteTree.Path, token)).Single(item => item.Label == "試験.bin");
        CheckStatus(await operations.Rename(remoteTree.Path, remoteFile, "renamed.bin")!);
        if (!(await files.ListAsync(remoteTree.Path, token)).Any(item => item.Label == "renamed.bin"))
            throw new InvalidOperationException("The remote rename was not applied.");
        CheckStatus(await operations.Delete(remote, [remoteFolder, remoteTree], question =>
            ValueTask.FromResult(question.Kind == TransferQuestionKind.Delete ? TransferChoice.Overwrite : TransferChoice.Skip))!);
        if ((await files.ListAsync(remote, token)).Length != 0)
            throw new InvalidOperationException("The remote recursive delete left fixture entries.");

        byte[] providerBytes = "bounded local provider"u8.ToArray();
        TransferPath providerSource = files.Child(remote, "provider.bin");
        var remoteHandle = await client.OpenAsync(providerSource.Remote!, write: true, token);
        await client.WriteAsync(remoteHandle, 0, providerBytes, token);
        await client.CloseAsync(remoteHandle, token);
        var providerEntry = (await files.ListAsync(remote, token)).Single(item => item.Label == "provider.bin");
        var entered = new TaskCompletionSource<ReadOnlyMemory<byte>>(TaskCreationOptions.RunContinuationsAsynchronously);
        var provider = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var blockedFiles = new TransferFiles(client, session.FileTransferWait, owner, beforeLocalWrite: async data =>
        {
            entered.TrySetResult(data);
            await provider.Task.WaitAsync(token);
        });
        var staging = new FileOperations(blockedFiles, owner, token);
        Task<string> pendingProvider = staging.Copy([providerEntry], download,
            _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
        try
        {
            var heldBytes = await entered.Task.WaitAsync(token);
            client.Dispose();
            using var reopenedClient = await session.OpenFileTransferAsync(token);
            var reopenedFiles = new TransferFiles(reopenedClient, session.FileTransferWait, owner);
            var reopened = new FileOperations(reopenedFiles, owner, token);
            var current = await reopenedFiles.ResolveAsync(true, ".", null, token);
            _ = await reopenedFiles.ListAsync(current, token);
            if (reopened.Create(current, "pending") is not null || reopened.Results.Count != 0)
                throw new InvalidOperationException("Reopening restored results or released a pending mutation.");
            if (!heldBytes.Span.SequenceEqual(providerBytes) || !owner.IsBusy || pendingProvider.IsCompleted)
                throw new InvalidOperationException("Channel release changed the local provider's admitted block.");
            try
            {
                using var unexpected = SftpClient.ReserveProviderStorage(30 * 1024 * 1024);
                throw new InvalidOperationException("The channel returned a block still owned by the local provider.");
            }
            catch (SftpException error) when (error.Failure == SftpFailure.Capacity) { }
            {
                await using var newSession = await TerminalSession.ConnectAsync(profile, token, interaction);
                using var newClient = await newSession.OpenFileTransferAsync(token);
                var newOwner = new FileOperationOwnership();
                var newFiles = new TransferFiles(newClient, newSession.FileTransferWait, newOwner);
                var newOperations = new FileOperations(newFiles, newOwner, token);
                var newDirectory = await newFiles.ResolveAsync(true, ".", null, token);
                CheckStatus(await newOperations.Create(newDirectory, "new-generation")!);
                if (!owner.IsBusy) throw new InvalidOperationException("Another SSH connection released the original provider.");
                newClient.Dispose();
            }
            provider.SetResult();
            string providerResult = await pendingProvider.WaitAsync(token);
            if (providerResult == "TransferFinished" || File.Exists(Path.Combine(target, "provider.bin")))
                throw new InvalidOperationException("Closing SFTP published a partial download.");
            while (owner.IsBusy) await Task.Delay(10, token);
            using (SftpClient.ReserveProviderStorage(30 * 1024 * 1024)) { }
            CheckStatus(await reopened.Create(current, "after-completion")!);
        }
        finally { provider.TrySetResult(); }

        static void CheckStatus(string status)
        {
            if (status != "TransferFinished") throw new InvalidOperationException(status);
        }
    }

    private static void AuthenticationDialogsIdentifyTheRecipient(App app)
    {
        app.Profiles.CreateProfile();
        var editor = app.Windows.OfType<ProfileEditorWindow>().Single();
        try
        {
            var editorView = (FormView)editor.Content;
            AssertSaveRequiresExplicitActivation(editorView, "Create");
            if (editor.Title != App.Text("NewProfileWindowTitle"))
                throw new InvalidOperationException("A new profile did not use the creation window title.");
            if (ProfileEditorHeading(editorView).Text != App.Text("NewProfile"))
                throw new InvalidOperationException("A new profile did not keep its creation heading.");
            if (((RadioButton)editorView.FindName("ProtocolSSH")).IsChecked != true)
                throw new InvalidOperationException("A new profile did not start with SSH selected.");
            var savedPassword = new CredentialReference("Shared password", "password");
            var savedKey = new CredentialReference("Shared key", "privateKey");
            var profile = ConnectionProfile.CreateSsh("Shared", "fixture.example", "original", password: savedPassword,
                methods: ["password", "publicKey"], privateKey: savedKey);
            var profileForm = new FormView();
            var profileEditor = new ProfileEditor(profileForm, profile, app);
            var telnetOption = (RadioButton)profileForm.FindName("ProtocolTelnet");
            var protocolChoices = (Panel)LogicalTreeHelper.GetParent(telnetOption);
            var telnetDescription = AssertDescriptionBefore(protocolChoices, "TelnetPrivacyNotice");
            if (telnetDescription.Visibility != Visibility.Collapsed)
                throw new InvalidOperationException("The clear-text notice appeared for SSH.");
            telnetOption.IsChecked = true;
            if (telnetDescription.Visibility != Visibility.Visible)
                throw new InvalidOperationException("Selecting Telnet did not show the clear-text notice.");
            ((RadioButton)profileForm.FindName("ProtocolSSH")).IsChecked = true;

            var sshFields = (StackPanel)profileForm.FindName("sshFields");
            var authentication = (StackPanel)profileForm.FindName("sshAuthenticationFields");
            var username = (TextBox)authentication.FindName("SshUsername");
            if (sshFields.FindName("SshUsername") is not null ||
                authentication.FindName("PrimarySshMethod") is not ComboBox primary ||
                authentication.FindName("SecondarySshMethod") is not ComboBox secondary ||
                authentication.FindName("SshPasswordSource") is not TextBox passwordSource ||
                authentication.FindName("PublicKey") is not TextBox privateKey ||
                authentication.FindName("AllowKeyboardInteractive") is not CheckBox keyboardInteractive)
                throw new InvalidOperationException("The SSH authentication fields were not grouped on their own page.");
            if (keyboardInteractive.Content is not TextBlock keyboardLabel ||
                keyboardLabel.Text != App.Text("AllowKeyboardInteractive") || keyboardInteractive.Parent != authentication ||
                authentication.Children.IndexOf(keyboardInteractive) <= authentication.Children.IndexOf(secondary))
                throw new InvalidOperationException("Keyboard-interactive authentication was not a standalone checkbox after the methods.");
            AssertStandaloneCheckBox((CheckBox)sshFields.FindName("SshLiveness"), "SshLiveness");
            var passwordRow = (Grid)passwordSource.Parent;
            var keyRow = (Grid)privateKey.Parent;
            AssertDescriptionBefore(passwordRow, "SshSavedPasswordDestinationNotice");
            CheckCredentialOrder(passwordRow, keyRow);
            primary.SelectedValue = "publicKey";
            CheckCredentialOrder(keyRow, passwordRow);
            if (!profileEditor.GetDraft().SshMethods.SequenceEqual(["publicKey", "password"]))
                throw new InvalidOperationException("Changing the first method did not swap the configured order.");
            primary.SelectedValue = "password";
            secondary.SelectedValue = "";
            if (keyRow.Parent is not StackPanel hiddenKey || hiddenKey.Parent is not null ||
                profileEditor.GetDraft().SshPrivateKey != savedKey)
                throw new InvalidOperationException("Removing the second method did not hide and retain the key reference.");
            secondary.SelectedValue = "publicKey";
            CheckCredentialOrder(passwordRow, keyRow);
            AssertDescriptionBefore((TextBox)profileForm.FindName("LogDirectory"), "NetworkLogDestinationNotice");
            string[] logKeys = ["RecordRaw", "RecordText", "RecordTerminal"];
            CheckBox[] logs = logKeys.Select(key => (CheckBox)profileForm.FindName(key)).ToArray();
            var choices = (WrapPanel)LogicalTreeHelper.GetParent(logs[0]);
            var loggingPage = (Panel)LogicalTreeHelper.GetParent(choices);
            int choicesIndex = loggingPage.Children.IndexOf(choices);
            if (choicesIndex < 1 || loggingPage.Children[choicesIndex - 1] is not TextBlock title ||
                title.Text != App.Text("RecordedLogs") || title.FontWeight != FontWeights.Bold ||
                !choices.Children.OfType<CheckBox>().SequenceEqual(logs) ||
                !logs.Select(check => ((TextBlock)check.Content).Text).SequenceEqual(logKeys.Select(App.Text)))
                throw new InvalidOperationException("The three recording choices did not share a single field title.");
            if (username.IsReadOnly || username.Text != "original")
                throw new InvalidOperationException("Saved credentials overrode the editable SSH username.");
            username.Text = "Changed";
            logs[0].IsChecked = logs[2].IsChecked = true;
            var changed = profileEditor.GetDraft();
            if (changed.SshUsername != "Changed" || changed.SshPassword != savedPassword || changed.SshPrivateKey != savedKey)
                throw new InvalidOperationException("Editing the SSH username changed the selected credentials.");
            if (!changed.RecordRaw || changed.RecordText || !changed.RecordTerminal)
                throw new InvalidOperationException("Recording choices were not independently editable.");

            Reset(passwordRow);
            if (passwordSource.Text != App.Text("AskAtConnect") || profileEditor.GetDraft().SshPassword is not null)
                throw new InvalidOperationException("Reset did not switch password authentication to entry at connection.");
            Reset(keyRow);
            try
            {
                _ = profileEditor.GetDraft();
                throw new InvalidOperationException("A profile could save with public-key authentication and no private key.");
            }
            catch (InvalidDataException error) when (error.Message == App.Text("ProfilePrivateKeyRequired")) { }
            secondary.SelectedValue = "";
            if (privateKey.Text != App.Text("NoPrivateKeySelected") || profileEditor.GetDraft().SshPrivateKey is not null)
                throw new InvalidOperationException("Reset did not remove the private-key reference.");

            void CheckCredentialOrder(Grid first, Grid second)
            {
                FrameworkElement FirstSlot(Grid row) => (FrameworkElement)((FrameworkElement)row.Parent).Parent;
                if (authentication.Children.IndexOf(FirstSlot(first)) != authentication.Children.IndexOf(primary) + 1 ||
                    authentication.Children.IndexOf(FirstSlot(second)) != authentication.Children.IndexOf(secondary) + 1)
                    throw new InvalidOperationException("Credential fields did not follow their method selectors.");
                foreach (Grid row in new[] { first, second })
                {
                    Button[] buttons = row.Children.OfType<Button>().ToArray();
                    if (buttons.Length != 2 || !Equals(buttons[0].Content, App.Text("Select")) ||
                        !Equals(buttons[1].Content, App.Text("Reset")) ||
                        Grid.GetColumn(buttons[0]) != 1 || Grid.GetColumn(buttons[1]) != 2)
                        throw new InvalidOperationException("Credential buttons were not placed beside the field.");
                }
            }

            static void Reset(Grid row) => row.Children.OfType<Button>()
                .Single(button => Equals(button.Content, App.Text("Reset"))).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));

            var destination = SshDestination.Parse("fixture.example", 2222);
            var challenge = new SshChallenge(destination, "Example", "Sign in", [new("User", true), new("Code", false)]);
            var (dialog, inputs) = TerminalTab.CreateSshChallengeForm(editor, challenge);
            try
            {
                var contents = (FormView)dialog.Content;
                if (contents.Body.Children[0] is not DialogField recipient || DockPanel.GetDock(recipient) != Dock.Top ||
                    !FindControls<DialogText>(recipient).Any(text => text.Text == destination.ToString()) ||
                    contents.Body.Children[1] is not TextBlock notice || notice.Text != App.Text("SshServerQuestions") ||
                    DockPanel.GetDock(notice) != Dock.Top || inputs is not [TextBox { IsUndoEnabled: false }, PasswordBox] ||
                    !FindControls<Button>(contents).Any(button => Equals(button.Content, App.Text("SendSshAnswers"))))
                    throw new InvalidOperationException("The SSH form did not keep the recipient above the scrolling server questions.");
            }
            finally { dialog.Close(); }

            var key = new VaultEntryInfo("Team key", "privateKey", "ssh-ed25519", "SHA256:fixture");
            var password = new VaultEntryInfo("Team\u2028password");
            VaultEntryInfo[] entries = [key, password, password with { Name = "Another password" },
                key with { Name = "Another key" }];
            var request = new SshPrivateKeyRequest(destination, "operator\u200B", null);
            var (keyPicker, keys) = VaultFileController.CreateCredentialPicker(editor, entries, "privateKey", request);
            try
            {
                string[] fields = FindControls<TextBox>(keyPicker).Where(box => box.IsReadOnly).Select(box => box.Text).ToArray();
                if (!fields.Contains(destination.ToString()) || !fields.Contains("operator<U+200B>") ||
                    keys.SelectedIndex != -1 || keys.Items.Count != 2 ||
                    !keys.Items[0].ToString()!.Split('\n').Contains(key.Fingerprint) ||
                    !keys.Items[1].ToString()!.Split('\n').Contains("Another key") ||
                    !FindControls<Button>(keyPicker).Any(button => button.IsDefault && button.IsCancel &&
                        Equals(button.Content, App.Text("CancelSshConnection"))))
                    throw new InvalidOperationException("Private-key selection must identify the SSH recipient and key before authentication.");
            }
            finally { keyPicker.Close(); }

            var (passwordPicker, passwords) = VaultFileController.CreateCredentialPicker(editor, entries, "password", null);
            try
            {
                string[][] rows = passwords.Items.Cast<object>().Select(item => item.ToString()!.Split('\n')).ToArray();
                if (rows.Length != 2 || rows[0] is not ["Team<U+2028>password"] || rows[1] is not ["Another password"])
                    throw new InvalidOperationException("The credential picker must identify passwords by their distinct names.");
            }
            finally { passwordPicker.Close(); }
        }
        finally { editor.Close(); }

        static TextBlock AssertDescriptionBefore(FrameworkElement control, string key)
        {
            var parent = (Panel)LogicalTreeHelper.GetParent(control);
            int index = parent.Children.IndexOf(control);
            if (index < 2 || parent.Children[index - 1] is not TextBlock description ||
                description.Text != App.Text(key) || description.Opacity >= 1 ||
                (parent.Children[index - 2] is Label label ? label.Content : parent.Children[index - 2])
                    is not TextBlock title || title.FontWeight != FontWeights.Bold)
                throw new InvalidOperationException($"The field did not put its description after its bold title: {key}.");
            return description;
        }
    }

    private static void AssertStandaloneCheckBox(CheckBox check, string key)
    {
        if (AutomationProperties.GetLabeledBy(check) is not Label { Content: TextBlock title } label ||
            title.Text != App.Text(key) || title.FontWeight != FontWeights.Bold ||
            check.Content is not TextBlock content || content.Text != App.Text("Enabled") ||
            LogicalTreeHelper.GetParent(check) is not Panel parent ||
            parent.Children.IndexOf(label) + 1 != parent.Children.IndexOf(check))
            throw new InvalidOperationException($"The enable check box did not have a separate title: {key}.");
    }

    private static Button AssertSaveRequiresExplicitActivation(FormView form, string key = "Save")
    {
        var save = FindControls<Button>(form).Single(button => Equals(button.Content, App.Text(key)));
        if (save.IsDefault || KeyboardNavigation.GetAcceptsReturn(save))
            throw new InvalidOperationException("The Save button could be activated by Enter.");
        return save;
    }

    private static void MainMenuOpensAndReusesManagementTabs(App app)
    {
#pragma warning disable WPF0001 // WPF Fluent theme integration.
        ThemeMode previous = app.ThemeMode;
        app.ThemeMode = ThemeMode.Dark;
        var window = new MainWindow(app);
        try
        {
            var chrome = System.Windows.Shell.WindowChrome.GetWindowChrome(window);
            if (window.WindowStyle != WindowStyle.None || chrome.CaptionHeight <= 0 || chrome.ResizeBorderThickness.Top <= 0)
                throw new InvalidOperationException("The tab strip did not replace the native caption.");
            var menuButton = (Button)window.FindName("menuButton");
            var tabs = (TabControl)window.FindName("tabs");
            Click("ToolsMenu", "Settings");
            var settings = (TabItem)tabs.SelectedItem;
            Click("FileMenu", "New");
            var editor = app.Windows.OfType<ProfileEditorWindow>().Single();
            try
            {
                Click("FileMenu", "New");
                if (tabs.Items.Count != 1 || editor.Owner is not null || !editor.IsVisible ||
                    !ReferenceEquals(editor, app.Windows.OfType<ProfileEditorWindow>().Single()))
                    throw new InvalidOperationException("New profile did not open or reuse an independent editor window.");
            }
            finally { editor.Close(); }
            Click("ToolsMenu", "HighlightSets");
            var highlights = (TabItem)tabs.SelectedItem;
            Click("ToolsMenu", "ProfileCatalog");
            if (tabs.Items.Count != 3 || tabs.SelectedContent is not FormView || settings == highlights)
                throw new InvalidOperationException("Management commands did not open independent tabs.");
            Click("ToolsMenu", "Settings");
            if (tabs.SelectedItem != settings || tabs.Items.Count != 3)
                throw new InvalidOperationException("Opening settings again discarded or duplicated its tab.");
            CheckTabStripLayout(window, menuButton, settings);
            CheckTabHeaderLabels(window, settings, highlights, expectedWidth: 240);
            CheckTabStripNavigation(window, tabs);
            var add = (Button)tabs.Template.FindName("newTabButton", tabs);
            var root = (FrameworkElement)window.Content;
            double lastTabEnd = tabs.Items.OfType<TabItem>()
                .Max(tab => tab.TranslatePoint(new Point(tab.ActualWidth, 0), root).X);
            if (add.TranslatePoint(new Point(), root).X < lastTabEnd - 1)
                throw new InvalidOperationException("The new-tab button is not beside the rightmost tab.");
            add.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, add));
            try
            {
                MenuItem[] actions = add.ContextMenu.Items.OfType<MenuItem>().ToArray();
                if (!add.ContextMenu.IsOpen || !Equals(actions.LastOrDefault()?.Header, App.Text("ProfileCatalog")) ||
                    actions.SkipLast(1).Any(item => item.HasItems || item.ToolTip is not string))
                    throw new InvalidOperationException("The new-tab menu did not open with direct profile actions.");
            }
            finally { add.ContextMenu.IsOpen = false; }
            string? openedProfile = null;
            var registered = MainWindow.CreateProfileMenuItem("My_Server", "fixture.ttty", path => openedProfile = path);
            registered.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent, registered));
            if (System.Windows.Automation.AutomationProperties.GetName(registered) != "My_Server" ||
                !Equals(registered.Header, "My__Server") || openedProfile != "fixture.ttty")
                throw new InvalidOperationException("The direct profile action did not preserve the display name or open its file.");
            var tools = ((Menu)window.FindName("mainMenu")).Items.OfType<MenuItem>()
                .Single(item => Equals(item.Header, App.Text("ToolsMenu")));
            var vault = tools.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("Vault")));
            if (!vault.Items.OfType<MenuItem>().Select(item => item.Header)
                .SequenceEqual(new[] { App.Text("UnlockVault"), App.Text("ManageVault"), App.Text("RestoreVault"), App.Text("ArchiveVault") }))
                throw new InvalidOperationException("The vault commands were not grouped under Credential vault.");

            DesktopInputUnavailableException? visualUnavailable = null;
            try { OpenMenuUsesWindowTextFont(window, menuButton, settings); }
            catch (DesktopInputUnavailableException exception) { visualUnavailable = exception; }
            bool? completed = null;
            var settingsForm = (FormView)settings.Content;
            AssertSaveRequiresExplicitActivation(settingsForm);
            var modal = new FormView(modal: true);
            bool saved = false;
            modal.AddButtons(() => saved = true);
            var modalSave = AssertSaveRequiresExplicitActivation(modal);
            modalSave.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, modalSave));
            if (!saved) throw new InvalidOperationException("An explicit click did not save the dialog.");
            var settingChecks = FindControls<CheckBox>(settingsForm).ToArray();
            AssertStandaloneCheckBox(settingChecks[0], "AutoCloseDisconnectedTabs");
            AssertStandaloneCheckBox(settingChecks[1], "BroadcastAcrossWindows");
            settingsForm.Completed += result => completed = result;
            int revision = app.SettingsRevision;
            var dismiss = TabCloseButton(settings);
            dismiss.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, dismiss));
            if (completed != false || tabs.Items.Count != 2 || !tabs.Items.Contains(highlights) || app.SettingsRevision != revision)
                throw new InvalidOperationException("The settings tab close button did not cancel its draft.");
            app.ThemeMode = ThemeMode.Light;
            if (menuButton.Foreground is not SolidColorBrush lightIcon || window.Background is not SolidColorBrush lightStrip ||
                lightIcon.Color.R >= lightStrip.Color.R)
                throw new InvalidOperationException("The tab strip did not update after changing to the light theme.");
            if (visualUnavailable is not null) throw visualUnavailable;

            void Click(string section, string action)
            {
                var group = ((Menu)window.FindName("mainMenu")).Items.OfType<MenuItem>()
                    .Single(item => Equals(item.Header, App.Text(section)));
                var command = group.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text(action)));
                command.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent, command));
            }
        }
        finally
        {
            window.Close();
            app.ThemeMode = previous;
        }
#pragma warning restore WPF0001
    }

    private static async Task EditorKeepsSavedRevisionAndRestoresDraft(App app)
    {
        string directory = Directory.CreateTempSubdirectory("TabTty-editor-test-").FullName;
        try
        {
            string path = Path.Combine(directory, "Initial.ttty");
            var profile = ConnectionProfile.CreateTelnet("Initial", "localhost");
            await profile.SaveNewAsync(path);
            var form = new FormView();
            app.Profiles.AddEditor(form, profile, path);
            var name = (TextBox)form.FindName("Name");
            var timeout = (TextBox)form.FindName("WaitSeconds");
            var save = FindControls<Button>(form).Single(button => Equals(button.Content, App.Text("Save")));
            var buttons = (StackPanel)save.Parent;
            var discard = buttons.Children.OfType<Button>().Single(button => Equals(button.Content, App.Text("DiscardChanges")));
            var close = buttons.Children.OfType<Button>().Single(button => Equals(button.Content, App.Text("CloseDialog")));
            if (!close.IsEnabled || buttons.Children.IndexOf(close) != buttons.Children.IndexOf(discard) + 1)
                throw new InvalidOperationException("The Close button was not available beside Discard changes.");
            bool? completed = null;
            form.Completed += result => completed = result;
            if (form.HasUnsavedChanges) throw new InvalidOperationException("A pristine editor has unsaved changes.");
            CheckActions(changed: false);
            name.Text = "Modified";
            CheckActions(changed: true);
            var navigation = FormNavigation(form);
            navigation.SelectedIndex = 2;
            navigation.SelectedIndex = 0;
            if (name.Text != "Modified" || !form.HasUnsavedChanges)
                throw new InvalidOperationException("Switching profile categories discarded the draft.");
            int confirmations = 0;
            form.RequestClose(() => { confirmations++; return false; });
            if (confirmations != 1 || completed is not null || name.Text != "Modified")
                throw new InvalidOperationException("Rejecting the close confirmation did not retain the draft.");
            name.Text = "Initial";
            if (form.HasUnsavedChanges) throw new InvalidOperationException("Reverting a field left the editor dirty.");
            CheckActions(changed: false);

            timeout.Text = "invalid";
            await ClickSave();
            if (!form.HasUnsavedChanges || completed is not null)
                throw new InvalidOperationException("A failed save cleared the draft or closed the editor.");
            CheckActions(changed: true);
            discard.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, discard));
            if (form.HasUnsavedChanges || completed is not null || timeout.Text == "invalid")
                throw new InvalidOperationException("Discard did not restore the initial values and keep the tab open.");
            CheckActions(changed: false);

            foreach (string revision in new[] { "First save", "Second save" })
            {
                name.Text = revision;
                await ClickSave();
                string renamed = Path.Combine(directory, revision + ".ttty");
                if (File.Exists(path)) throw new InvalidOperationException("The old profile name was not removed.");
                path = renamed;
                if (form.HasUnsavedChanges || completed is not null ||
                    (await ConnectionProfile.LoadAsync(path)).DisplayName != revision)
                    throw new InvalidOperationException("Saving did not advance the saved revision while keeping the tab open.");
                CheckActions(changed: false);
            }
            name.Text = "Unsaved";
            discard.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, discard));
            if (name.Text != "Second save" || form.HasUnsavedChanges || completed is not null)
                throw new InvalidOperationException("Discard did not restore the most recent saved revision.");
            name.Text = "Discard on close";
            form.RequestClose(() => { confirmations++; return true; });
            if (confirmations != 2 || completed != false || (await ConnectionProfile.LoadAsync(path)).DisplayName != "Second save")
                throw new InvalidOperationException("Accepting the close confirmation did not discard the unsaved draft.");

            void CheckActions(bool changed)
            {
                if (save.IsEnabled != changed || discard.IsEnabled != changed || !close.IsEnabled)
                    throw new InvalidOperationException("The editor buttons did not reflect its unsaved changes.");
            }

            async Task ClickSave()
            {
                save.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, save));
                using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
                while (form.IsBusy) await Task.Delay(10, deadline.Token);
            }
        }
        finally { Directory.Delete(directory, recursive: true); }
    }

    private static void OpenMenuUsesWindowTextFont(Window window, Button button, TabItem tab)
    {
        RequireDesktopInput();
        var menu = (Menu)window.FindName("mainMenu");
        var root = (FrameworkElement)window.Content;
        window.Width = 960;
        window.Height = 620;
        window.Show();
        window.Activate();
        var source = PresentationSource.FromVisual(window);
        menu.Opacity = 0;
        try
        {
            root.Measure(new Size(960, 620));
            root.Arrange(new Rect(0, 0, 960, 620));
            root.UpdateLayout();
            var dismiss = TabCloseButton(tab);
            Point closePosition = dismiss.TranslatePoint(new Point(dismiss.ActualWidth / 2, dismiss.ActualHeight / 2), root);
            var inputHit = root.InputHitTest(closePosition);
            DependencyObject? hit = inputHit as DependencyObject;
            while (hit is Visual && hit != dismiss) hit = VisualTreeHelper.GetParent(hit);
            if (hit != dismiss || !System.Windows.Shell.WindowChrome.GetIsHitTestVisibleInChrome(dismiss))
                throw new InvalidOperationException($"The tab close button was not hit. Target: {inputHit?.GetType().Name}.");

            button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, button));
            Dispatcher.CurrentDispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
            if (!menu.IsVisible || !ReferenceEquals(PresentationSource.FromVisual(menu), source))
                throw new InvalidOperationException("The menu did not open inside the window.");
            var group = (MenuItem)menu.Items[0];
            var nextGroup = (MenuItem)menu.Items[1];
            var panel = (Border)menu.Template.FindName("mainMenuPanel", menu);
            double panelRight = panel.TranslatePoint(new Point(panel.ActualWidth, 0), root).X;
            if (Math.Abs(panelRight - root.ActualWidth) > 1)
                throw new InvalidOperationException("The root menu did not align with the window's right edge.");
            var arrow = (TextBlock)group.Template.FindName("submenuArrow", group);
            var label = (ContentPresenter)group.Template.FindName("label", group);
            var nextLabel = (ContentPresenter)nextGroup.Template.FindName("label", nextGroup);
            double labelRight = label.TranslatePoint(new Point(label.ActualWidth, 0), root).X;
            double nextLabelRight = nextLabel.TranslatePoint(new Point(nextLabel.ActualWidth, 0), root).X;
            if (!arrow.IsVisible || arrow.Text != "\uE76B" || arrow.TranslatePoint(new Point(arrow.ActualWidth, 0), root).X >
                label.TranslatePoint(new Point(), root).X || Math.Abs(labelRight - nextLabelRight) > 1)
                throw new InvalidOperationException("The menu did not align labels to the right with a leftward arrow.");
            Point nextPosition = nextGroup.TranslatePoint(new Point(), root);
            var command = (MenuItem)group.Items[0];
            group.IsSubmenuOpen = true;
            root.UpdateLayout();
            if (!command.IsVisible || !ReferenceEquals(PresentationSource.FromVisual(command), source))
                throw new InvalidOperationException($"The submenu did not open inside the window. " +
                    $"Open={group.IsSubmenuOpen}, loaded={group.IsLoaded}, visible={command.IsVisible}, " +
                    $"inline={group.Template.FindName("submenu", group) is not null}.");
            var category = new Rect(group.TranslatePoint(new Point(), root), group.RenderSize);
            var row = new Rect(command.TranslatePoint(new Point(), root), command.RenderSize);
            if (row.Left < 0 || row.Right > category.Left ||
                nextPosition != nextGroup.TranslatePoint(new Point(), root))
                throw new InvalidOperationException("The submenu did not open beside its category within the window.");
            var rowCenter = command.TranslatePoint(new Point(command.ActualWidth / 2, command.ActualHeight / 2), window);
            if (MainWindow.Ancestor<MenuItem>(window.InputHitTest(rowCenter) as DependencyObject) != command)
                throw new InvalidOperationException("The displayed submenu command did not receive mouse hit testing.");
            if (group.FontFamily.Source != window.FontFamily.Source ||
                command.FontFamily.Source != window.FontFamily.Source)
                throw new InvalidOperationException(
                    $"The open menu uses {group.FontFamily.Source} and {command.FontFamily.Source} for its text.");
        }
        finally
        {
            if (menu.IsVisible) button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, button));
            menu.Opacity = 1;
        }
    }

    private static void MainMenuAcceptsKeyboardCommands()
    {
        RequireDesktopInput();
        var window = new MainWindow((App)Application.Current);
        try
        {
            window.Show();
            window.Activate();
            var button = (Button)window.FindName("menuButton");
            var menu = (Menu)window.FindName("mainMenu");
            var file = (MenuItem)menu.Items[0];
            var edit = (MenuItem)menu.Items[1];
            button.Focus();
            button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, button));
            WaitForInput();
            if (!file.IsKeyboardFocused)
                throw new InvalidOperationException($"The application menu did not receive keyboard focus. " +
                    $"Active={window.IsActive}, menu={menu.IsVisible}, windowHandle={new WindowInteropHelper(window).Handle}, " +
                    $"foreground={VisualCheckForegroundWindow()}, focused={Keyboard.FocusedElement?.GetType().Name}.");
            Press(Key.Down);
            if (!edit.IsKeyboardFocused) throw new InvalidOperationException("Down did not select the next category.");
            Press(Key.Up);
            Press(Key.Left);
            var first = (MenuItem)file.Items[0];
            if (!file.IsSubmenuOpen || !first.IsKeyboardFocused)
                throw new InvalidOperationException("Left did not open the category and focus its first command.");
            Press(Key.Right);
            if (file.IsSubmenuOpen || !file.IsKeyboardFocused)
                throw new InvalidOperationException("Right did not return focus to the category.");
            Press(Key.Up);
            var tools = (MenuItem)menu.Items[^1];
            if (!tools.IsKeyboardFocused) throw new InvalidOperationException("Up did not wrap to the last category.");
            Press(Key.Enter);
            var vault = tools.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("Vault")));
            if (!vault.IsKeyboardFocused) Press(Key.Down);
            if (!vault.IsKeyboardFocused) throw new InvalidOperationException("Down did not focus the vault submenu.");
            Press(Key.Left);
            var unlock = (MenuItem)vault.Items[0];
            if (!unlock.IsKeyboardFocused)
                throw new InvalidOperationException("The nested submenu did not receive keyboard focus.");
            if (unlock.TranslatePoint(new Point(unlock.ActualWidth, 0), window).X > vault.TranslatePoint(new Point(), window).X)
                throw new InvalidOperationException("The nested submenu did not continue the leftward cascade.");
            Press(Key.Left);
            if (!unlock.IsKeyboardFocused)
                throw new InvalidOperationException("Left moved away from a command without a submenu.");
            Press(Key.Escape);
            if (!vault.IsKeyboardFocused || vault.IsSubmenuOpen || !tools.IsSubmenuOpen)
                throw new InvalidOperationException("Escape did not close only the nested submenu.");
            Press(Key.Escape);
            if (!tools.IsKeyboardFocused || tools.IsSubmenuOpen || !menu.IsVisible)
                throw new InvalidOperationException("Escape did not return from the submenu to the main menu.");
            Press(Key.Escape);
            if (menu.IsVisible || !button.IsKeyboardFocused)
                throw new InvalidOperationException("Escape did not close the application menu and restore focus.");

            button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, button));
            WaitForInput();
            var windowMenu = (MenuItem)menu.Items[3];
            windowMenu.Focus();
            Press(Key.Left);
            var tabGroups = windowMenu.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("TabGroups")));
            tabGroups.Focus();
            Press(Key.Left);
            var split = (MenuItem)tabGroups.Items[0];
            if (!split.IsKeyboardFocused || !ReferenceEquals(split.Style, menu.Resources["ApplicationMenuItem"]) ||
                !ReferenceEquals(PresentationSource.FromVisual(split), PresentationSource.FromVisual(window)))
                throw new InvalidOperationException("A dynamically populated submenu did not open inside the window.");
            button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, button));

            window.Width = window.MinWidth;
            window.Height = window.MinHeight;
            for (int index = 0; index < 12; index++)
                file.Items.Add(new MenuItem { Header = $"Fixture command {index}" });
            button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, button));
            WaitForInput();
            Press(Key.Left);
            var flyout = (ApplicationSubmenu)file.Template.FindName("submenu", file);
            var scroll = FindControls<ScrollViewer>(flyout.Child!).Single();
            var last = (MenuItem)file.Items[^1];
            Press(Key.Up);
            if (scroll.ScrollableHeight <= 0 || scroll.VerticalOffset <= 0 || !last.IsKeyboardFocused)
                throw new InvalidOperationException("Keyboard navigation did not scroll the submenu in a small window.");
            if (!System.Windows.Shell.WindowChrome.GetIsHitTestVisibleInChrome(last))
                throw new InvalidOperationException("Submenu rows could not receive mouse input over the window caption.");
            Press(Key.Escape);
            Press(Key.Up);
            Press(Key.Left);
            var settings = tools.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("Settings")));
            settings.Focus();
            Press(Key.Enter);
            if (menu.IsVisible || ((TabControl)window.FindName("tabs")).SelectedContent is not FormView)
                throw new InvalidOperationException("Invoking a submenu command did not open its tab and close the menu.");
        }
        finally { window.Close(); }

        void Press(Key key)
        {
            var source = PresentationSource.FromVisual(window);
            var focused = (UIElement)Keyboard.FocusedElement;
            var args = new KeyEventArgs(Keyboard.PrimaryDevice, source, Environment.TickCount, key)
                { RoutedEvent = Keyboard.PreviewKeyDownEvent };
            focused.RaiseEvent(args);
            if (!args.Handled)
            {
                args.RoutedEvent = Keyboard.KeyDownEvent;
                focused.RaiseEvent(args);
            }
            WaitForInput();
        }

        static void WaitForInput() => Dispatcher.CurrentDispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
    }

    [DllImport("user32.dll", EntryPoint = "GetForegroundWindow", ExactSpelling = true)]
    private static extern nint VisualCheckForegroundWindow();

    private static void MainMenuOpensNestedSubmenusWithMouse()
    {
        RequireDesktopInput();
        var window = new MainWindow((App)Application.Current)
        {
            Width = 880, Height = 560, WindowStartupLocation = WindowStartupLocation.CenterScreen,
        };
        if (!GetCursorPos(out var original)) throw new InvalidOperationException("The test could not read the mouse position.");
        try
        {
            window.Show();
            window.Activate();
            var button = (Button)window.FindName("menuButton");
            var menu = (Menu)window.FindName("mainMenu");
            var tools = (MenuItem)menu.Items[^1];
            var vault = tools.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("Vault")));
            var unlock = (MenuItem)vault.Items[0];
            CheckCascade();
            window.Width = window.MinWidth;
            window.Height = window.MinHeight;
            window.UpdateLayout();
            CheckCascade();

            void CheckCascade()
            {
                MoveMouseTo(button);
                button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, button));
                Dispatcher.CurrentDispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
                WaitFor(() => IsDisplayed(tools), "the first level to open");
                MoveMouseTo(tools);
                WaitFor(() => IsDisplayed(vault), "the second level to open");
                ClickMouse();
                if (!menu.IsVisible || !tools.IsSubmenuOpen || !IsDisplayed(vault))
                    throw new InvalidOperationException("Clicking an expanded category closed the application menu or its submenu.");
                MoveMouseTo(vault);
                WaitFor(() => IsDisplayed(unlock), "the third level to open");
                ClickMouse();
                if (!menu.IsVisible || !tools.IsSubmenuOpen || !vault.IsSubmenuOpen || !IsDisplayed(unlock))
                    throw new InvalidOperationException("Clicking an expanded nested category closed a menu.");
                MoveMouseTo(unlock);
                if (!tools.IsSubmenuOpen || !vault.IsSubmenuOpen)
                    throw new InvalidOperationException("Moving the mouse onto the third level closed its parent menu.");
                button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, button));
                WaitFor(() => !menu.IsVisible && Mouse.Captured != menu, "the menu to close and release the mouse");
            }
        }
        finally
        {
            window.Close();
            SetCursorPos(original.X, original.Y);
        }

        bool IsDisplayed(MenuItem item) => item.IsVisible && item.ActualWidth > 0 && item.ActualHeight > 0 &&
            ReferenceEquals(PresentationSource.FromVisual(item), PresentationSource.FromVisual(window));

        void MoveMouseTo(FrameworkElement item)
        {
            window.UpdateLayout();
            var center = new Point(item.ActualWidth / 2, item.ActualHeight / 2);
            var hit = window.InputHitTest(item.TranslatePoint(center, window)) as Visual;
            if (hit is null || (hit != item && !item.IsAncestorOf(hit)))
                throw new InvalidOperationException($"The center of {item} was covered by {hit}.");
            var point = item.PointToScreen(center);
            if (!SetCursorPos((int)Math.Round(point.X), (int)Math.Round(point.Y)))
                throw new InvalidOperationException("The test could not move the mouse.");
            WaitFor(() => Mouse.DirectlyOver is Visual over && (over == item || item.IsAncestorOf(over)), $"the mouse to reach {item}");
        }

        static void ClickMouse()
        {
            const uint leftDown = 0x0002;
            const uint leftUp = 0x0004;
            MouseEvent(leftDown, 0, 0, 0, 0);
            MouseEvent(leftUp, 0, 0, 0, 0);
            Dispatcher.CurrentDispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
        }

        static void WaitFor(Func<bool> ready, string expected)
        {
            var deadline = System.Diagnostics.Stopwatch.StartNew();
            while (!ready() && deadline.Elapsed < TimeSpan.FromSeconds(3))
            {
                Dispatcher.CurrentDispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
                Thread.Sleep(10);
            }
            if (!ready()) throw new InvalidOperationException(
                $"Timed out waiting for {expected} (capture: {Mouse.Captured?.GetType().Name}, hit: {Mouse.DirectlyOver?.GetType().Name}).");
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct CursorPosition { internal int X, Y; }

    [DllImport("user32.dll", ExactSpelling = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetCursorPos(out CursorPosition point);

    [DllImport("user32.dll", ExactSpelling = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool SetCursorPos(int x, int y);

    [DllImport("user32.dll", EntryPoint = "mouse_event", ExactSpelling = true)]
    private static extern void MouseEvent(uint flags, uint dx, uint dy, uint data, nuint extraInfo);

    private sealed class DesktopInputUnavailableException(string message) : Exception(message);

    private static void RequireDesktopInput()
    {
        var control = new TextBox();
        var probe = new Window { Content = control, Width = 160, Height = 100, ShowInTaskbar = false };
        try
        {
            probe.Show();
            probe.Activate();
            control.Focus();
            Dispatcher.CurrentDispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
            bool captured = Mouse.Capture(control, CaptureMode.SubTree);
            nint foreground = VisualCheckForegroundWindow();
            if (captured) Mouse.Capture(null);
            if (foreground == 0 && !captured)
                throw new DesktopInputUnavailableException(
                    $"An independent WPF window could not acquire foreground input or mouse capture (focused={control.IsKeyboardFocused}).");
        }
        finally { probe.Close(); }
    }

    private static void CheckTabStripLayout(Window window, Button menu, TabItem item)
    {
        const int width = 1120, height = 620;
        var root = (FrameworkElement)window.Content;
        root.Measure(new Size(width, height));
        root.Arrange(new Rect(0, 0, width, height));
        root.UpdateLayout();
        Point menuPosition = menu.TranslatePoint(new Point(), root);
        Point tabPosition = item.TranslatePoint(new Point(), root);
        if (menuPosition.X <= tabPosition.X + item.ActualWidth || menuPosition.Y > 12 ||
            menu.ActualWidth <= 0 || item.ActualHeight <= 0)
            throw new InvalidOperationException("The menu and window buttons did not fit next to the tabs.");
        var captionButtons = new[] { "minimizeButton", "maximizeButton", "closeButton" }
            .Select(name => (Button)window.FindName(name)).ToArray();
        double captionRight = root.ActualWidth - captionButtons.Sum(button => button.ActualWidth);
        foreach (Button button in captionButtons)
        {
            var position = button.TranslatePoint(new Point(), root);
            if (button.ActualWidth != 46 || button.ActualHeight != 32 ||
                Math.Abs(position.X - captionRight) > 0.5 || Math.Abs(position.Y) > 0.5)
                throw new InvalidOperationException("The caption buttons were not flush with the upper-right corner.");
            captionRight += button.ActualWidth;
        }
        var tabs = (TabControl)window.FindName("tabs");
        var strip = (Border)tabs.Template.FindName("tabStripRow", tabs);
        if (strip.BorderThickness.Bottom != 0)
            throw new InvalidOperationException("The tab strip drew a bottom border.");
        if (menu.Foreground is not SolidColorBrush foreground || window.Background is not SolidColorBrush background ||
            foreground.Color.R <= background.Color.R)
            throw new InvalidOperationException("The menu icon did not contrast with the dark tab strip.");
        var applicationMenu = (Menu)window.FindName("mainMenu");
        applicationMenu.ApplyTemplate();
        var menuPanel = (Border)applicationMenu.Template.FindName("mainMenuPanel", applicationMenu);
        if (menuPanel.Background is not SolidColorBrush menuBackground ||
            applicationMenu.Foreground is not SolidColorBrush menuForeground ||
            menuBackground.Color.R >= menuForeground.Color.R)
            throw new InvalidOperationException("The application menu did not use the dark theme.");

        if (Environment.GetEnvironmentVariable("TABTTY_CHROME_RENDER_ARTIFACT") is { } artifact)
            RenderLayoutPreview(root, window.Background, artifact);
    }

    private static void ManagementPagesShareResponsiveLayout(App app)
    {
#pragma warning disable WPF0001 // WPF Fluent theme integration.
        ThemeMode previous = app.ThemeMode;
        app.ThemeMode = ThemeMode.Dark;
        var window = new MainWindow(app);
        try
        {
            app.Profiles.Show(window);
            window.OpenForm("ManageVault", app.Vault.BuildManagement);
            app.Highlights.Show(window);
            OpenSettings(window);
            var tabs = (TabControl)window.FindName("tabs");
            var root = (FrameworkElement)window.Content;
            string[] titleKeys = ["ProfileCatalog", "ManageVault", "HighlightSets", "Settings"];
            if (tabs.Items.Count != titleKeys.Length) throw new InvalidOperationException("A management page failed to open.");
            for (int index = 0; index < titleKeys.Length; index++)
            {
                tabs.SelectedIndex = index;
                var form = (FormView)tabs.SelectedContent;
                bool detailsPage = titleKeys[index] is "ProfileCatalog" or "ManageVault" or "HighlightSets";
                var heading = FindControls<TextBlock>(form).SingleOrDefault(text =>
                    AutomationProperties.GetHeadingLevel(text) == AutomationHeadingLevel.Level1);
                if (heading?.Text != App.Text(titleKeys[index]))
                    throw new InvalidOperationException("The management page did not begin with its localized heading.");
                if (detailsPage)
                {
                    Layout(new Size(1000, 660));
                    Border? frame;
                    if (titleKeys[index] == "ProfileCatalog")
                    {
                        var groups = form.Body.Children.OfType<TabControl>().Single();
                        var presenter = groups.Template.FindName("PART_SelectedContentHost", groups) as ContentPresenter;
                        frame = presenter is null ? null : VisualTreeHelper.GetParent(presenter) as Border;
                    }
                    else frame = form.Body.Children.OfType<Border>().Single(border => FindControls<ListView>(border).Any());
                    if (frame is null || frame.BorderThickness != new Thickness(1))
                        throw new InvalidOperationException("The details page does not have a shared rectangular content frame.");
                    double tallHeight = frame.ActualHeight;
                    Layout(new Size(520, 460));
                    if (frame.ActualHeight <= 0 || tallHeight - frame.ActualHeight < 150)
                        throw new InvalidOperationException("The details frame did not follow the available height.");
                }
                if (titleKeys[index] == "Settings")
                {
                    foreach (var size in new[] { new Size(1112, 696), new Size(520, 460), new Size(1920, 1040) })
                    {
                        Layout(size);
                        CheckEditorStatusLayout(window, form, titleKeys[index]);
                    }
                }

                if (titleKeys[index] == "ManageVault")
                {
                    var entries = FindControls<ListView>(form).Single();
                    string path = ProfileLocation.Normalize(app.VaultPath);
                    string expectedPath = string.Format(App.Text("VaultPathDisplay"), path);
                    if (FindControls<TabControl>(form).Any() ||
                        !FindControls<TextBlock>(form).Any(label => label.Text == expectedPath) ||
                        FindControls<TextBox>(form).Any(field => field.Text == path))
                        throw new InvalidOperationException("Vault management did not show the path as plain text under a single list.");
                    var actions = FindControls<Button>(form).Select(button => button.Content).OfType<string>();
                    var rowActions = entries.ContextMenu.Items.OfType<MenuItem>().Select(item => item.Header);
                    string[] expected = ["AddVaultPassword", "ImportPrivateKey", "BackupVault", "RestoreVault",
                        "ChangeMaster", "RecheckFilePublication", "ArchiveVault"];
                    if (System.Windows.Automation.AutomationProperties.GetName(entries) != App.Text("VaultEntries") ||
                        !expected.Select(App.Text).All(actions.Contains) ||
                        !new[] { "VaultEditEntry", "VaultDeleteEntry", "CopyMacroReference" }.Select(App.Text).All(rowActions.Contains))
                        throw new InvalidOperationException("Vault entries and their operations were not on the landing page.");
                }
                if (titleKeys[index] == "Settings")
                {
                    AssertNavigation(form, "SettingsLanguageAndTheme", "SettingsTerminalDefaults", "SettingsTabBehavior",
                        "SettingsKeyboardShortcuts", "SettingsLogNaming", "SettingsVault");
                }
                if (Environment.GetEnvironmentVariable("TABTTY_MANAGEMENT_RENDER_DIR") is { } folder &&
                    titleKeys[index] is "ManageVault" or "Settings")
                {
                    Layout(new Size(1000, 660));
                    RenderLayoutPreview(root, window.Background, Path.Combine(folder, titleKeys[index] + ".png"));
                }
            }

            var darkTitleBand = CheckManagementTitleBands();
            app.ThemeMode = ThemeMode.Light;
            var lightTitleBand = CheckManagementTitleBands();
            if (lightTitleBand.Background == darkTitleBand.Background)
                throw new InvalidOperationException("The management title backgrounds did not update when the theme changed.");
            app.ThemeMode = ThemeMode.Dark;

            CheckModalStatusLayout();
            var editor = new ProfileEditorWindow(app, "NewProfile", null, ProfileEditor.NewProfile("ssh"), creating: true);
            try
            {
                var form = (FormView)editor.Content;
                AssertNavigation(form, "ProfileConnectionGroup", "ProfileAuthenticationGroup",
                    "ProfileTerminalGroup", "ProfileLoggingGroup", "PostConnectionMacro");
                foreach (var size in new[] { new Size(520, 460), new Size(940, 660), new Size(1920, 1040) })
                {
                    form.Measure(size);
                    form.Arrange(new Rect(size));
                    form.UpdateLayout();
                    CheckNavigationEditorActionsLayout(form);
                }
                CheckProfileTitleBand(darkTitleBand);
                app.ThemeMode = ThemeMode.Light;
                CheckProfileTitleBand(lightTitleBand);
                app.ThemeMode = ThemeMode.Dark;
                if (Environment.GetEnvironmentVariable("TABTTY_MANAGEMENT_RENDER_DIR") is { } preview)
                {
                    form.Measure(new Size(940, 660));
                    form.Arrange(new Rect(0, 0, 940, 660));
                    form.UpdateLayout();
                    RenderLayoutPreview(form, editor.Background, Path.Combine(preview, "NewProfile.png"));
                }

                void CheckProfileTitleBand((Color Background, double VerticalInsets) expected)
                {
                    var heading = ProfileEditorHeading(form);
                    if (heading.Parent is not Border { Background: SolidColorBrush background } band ||
                        background.Color != expected.Background || Math.Abs(band.ActualWidth - form.ActualWidth) > 1 ||
                        Math.Abs(TitleBandInsets(band, heading) - expected.VerticalInsets) > 1 ||
                        Math.Abs(band.TranslatePoint(new Point(), form).Y) > 0.01)
                        throw new InvalidOperationException($"The profile editor title did not match Settings in {app.ThemeMode} mode.");
                }
            }
            finally { editor.Close(); }

            (Color Background, double VerticalInsets) CheckManagementTitleBands()
            {
                Color background = default;
                double verticalInsets = 0;
                for (int index = 0; index < titleKeys.Length; index++)
                {
                    tabs.SelectedIndex = index;
                    Layout(new Size(1000, 660));
                    var selected = (TabItem)tabs.SelectedItem;
                    var unselected = (TabItem)tabs.Items[(index + 1) % titleKeys.Length];
                    var form = (FormView)tabs.SelectedContent;
                    if (titleKeys[index] == "ProfileCatalog") CheckVaultStatusSeparator(window, form);
                    var heading = FindControls<TextBlock>(form).Single(text =>
                        AutomationProperties.GetHeadingLevel(text) == AutomationHeadingLevel.Level1);
                    if (form.Background is not null || heading.Background is not null ||
                        heading.Parent is not Border { Background: SolidColorBrush title } titleBand ||
                        selected.Template.FindName("Border", selected) is not Border { Background: SolidColorBrush active } activeTab ||
                        unselected.Template.FindName("Border", unselected) is not Border { Background: SolidColorBrush inactive } ||
                        title.Color != active.Color || title.Color == inactive.Color)
                        throw new InvalidOperationException($"The {titleKeys[index]} page did not confine its selected tab color to the title in {app.ThemeMode} mode.");
                    Point titleTop = titleBand.TranslatePoint(new Point(), root);
                    double tabBottom = activeTab.TranslatePoint(new Point(0, activeTab.ActualHeight), root).Y;
                    if (titleTop.Y > tabBottom || tabBottom - titleTop.Y > 1 ||
                        Math.Abs(titleBand.ActualWidth - form.ActualWidth) > 1 ||
                        titleBand.ActualHeight <= heading.ActualHeight)
                        throw new InvalidOperationException($"The {titleKeys[index]} title background did not meet the selected tab across the page.");
                    double insets = TitleBandInsets(titleBand, heading);
                    if (index == 0) verticalInsets = insets;
                    else if (Math.Abs(insets - verticalInsets) > 1)
                        throw new InvalidOperationException($"The {titleKeys[index]} title band did not match the other management pages' vertical spacing.");
                    background = title.Color;
                }
                return (background, verticalInsets);
            }

            static double TitleBandInsets(Border band, TextBlock heading) =>
                band.ActualHeight + band.Margin.Top - heading.ActualHeight;

            void Layout(Size size)
            {
                root.Measure(size);
                root.Arrange(new Rect(size));
                root.UpdateLayout();
            }
        }
        finally
        {
            window.Close();
            app.ThemeMode = previous;
        }
#pragma warning restore WPF0001
    }

    private static void AssertNavigation(FormView form, params string[] titles)
    {
        var navigation = FormNavigation(form);
        var layout = (Grid)LogicalTreeHelper.GetParent(navigation);
        var heading = FindControls<TextBlock>(form).Single(text =>
            AutomationProperties.GetHeadingLevel(text) == AutomationHeadingLevel.Level1);
        var scroller = layout.Children.OfType<ScrollViewer>().Single();
        bool titleAboveColumns = heading.Parent == layout && Grid.GetRow(heading) == 0 && Grid.GetColumnSpan(heading) == 2 ||
            heading.Parent is Border titleBand && titleBand.Parent == form.Body && DockPanel.GetDock(titleBand) == Dock.Top;
        if (!titleAboveColumns ||
            Grid.GetRow(navigation) != 1 || Grid.GetColumn(navigation) != 0 ||
            Grid.GetRow(scroller) != 1 || Grid.GetColumn(scroller) != 1)
            throw new InvalidOperationException("The page title did not span the navigation and settings columns.");
        var pages = FormFields(form).Children.OfType<Panel>().Concat(layout.Children.OfType<DockPanel>()).ToArray();
        if (!navigation.Items.OfType<ListBoxItem>().Select(item => ((TextBlock)item.Content).Text)
            .SequenceEqual(titles.Select(App.Text)) || pages.Length != titles.Length)
            throw new InvalidOperationException("The settings categories did not match the available pages.");
        for (int index = 0; index < pages.Length; index++)
        {
            navigation.SelectedIndex = index;
            if (pages[index].Visibility != Visibility.Visible ||
                pages.Where((_, other) => other != index).Any(page => page.Visibility != Visibility.Collapsed))
                throw new InvalidOperationException("Selecting a settings category did not show its page.");
        }
        navigation.SelectedIndex = 0;
    }

    private static ListBox FormNavigation(FormView form) => FindControls<ListBox>(form)
        .Single(list => AutomationProperties.GetName(list) == App.Text("SettingsCategories"));

    private static IEnumerable<T> FindControls<T>(DependencyObject parent) where T : DependencyObject
    {
        foreach (DependencyObject child in LogicalTreeHelper.GetChildren(parent).OfType<DependencyObject>())
        {
            if (child is T match) yield return match;
            foreach (T descendant in FindControls<T>(child)) yield return descendant;
        }
    }

    private static StackPanel FormFields(FormView form) =>
        (StackPanel)FindControls<ScrollViewer>(form.Body).Single(view => view.Content is StackPanel).Content;

    private static FormView OpenMaintenanceForTest(MainWindow window)
    {
        var menu = (Menu)window.FindName("mainMenu");
        var tools = menu.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("ToolsMenu")));
        var maintenance = tools.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("SettingsMaintenance")));
        maintenance.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent, maintenance));
        return (FormView)((TabControl)window.FindName("tabs")).SelectedContent;
    }

    private static Button MaintenanceActionButton(FormView form, string section, string action)
    {
        var fields = FormFields(form);
        var label = fields.Children.OfType<TextBlock>().Single(text => text.Text == App.Text(section));
        var row = (Panel)fields.Children[fields.Children.IndexOf(label) + 1];
        return row.Children.OfType<Button>().Single(button => Equals(button.Content, App.Text(action)));
    }

    private static FixedChoiceBox SettingsChoice(FormView form, string key) => FindControls<FixedChoiceBox>(form)
        .Single(choice => AutomationProperties.GetLabeledBy(choice) is Label { Content: TextBlock label } &&
            label.Text == App.Text(key));

    private static void OpenSettings(MainWindow window)
    {
        var tools = ((Menu)window.FindName("mainMenu")).Items.OfType<MenuItem>()
            .Single(item => Equals(item.Header, App.Text("ToolsMenu")));
        var settings = tools.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("Settings")));
        settings.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent, settings));
    }

    private static async Task SettingsSwitchLanguageAndThemeInOpenWindows(App app)
    {
        var window = new MainWindow(app);
        string originalLanguage = app.LanguageChoice;
        string originalTheme = app.ThemeChoice;
        try
        {
            OpenSettings(window);
            var tabs = (TabControl)window.FindName("tabs");
            var form = (FormView)tabs.SelectedContent;
            var language = SettingsChoice(form, "Language");
            var theme = SettingsChoice(form, "Theme");
            var save = FindControls<Button>(form).Single(button => Equals(button.Content, App.Text("Save")));

            await Apply("ja", "dark", "設定", "認証情報 vault", "vault の管理");
            await Apply("en", "light", "Settings", "Credential vault", "Vault management");
            bool systemJapanese = SystemLanguage.Resolve() == "ja";
            await Apply("system", "system", systemJapanese ? "設定" : "Settings",
                systemJapanese ? "認証情報 vault" : "Credential vault", systemJapanese ? "vault の管理" : "Vault management");

            async Task Apply(string languageCode, string themeMode, string settingsLabel,
                string vaultLabel, string manageLabel)
            {
                language.SelectedId = languageCode;
                theme.SelectedId = themeMode;
                save.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, save));
                using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
                while (form.IsBusy) await Task.Delay(15, deadline.Token);
                if (app.LanguageChoice != languageCode || app.ThemeChoice != themeMode || tabs.SelectedContent != form)
                    throw new InvalidOperationException("Saving did not apply language and theme in the open settings tab.");

                var menu = (Menu)window.FindName("mainMenu");
                var tools = menu.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("ToolsMenu")));
                var vault = tools.Items.OfType<MenuItem>().Single(item => Equals(item.Header, vaultLabel));
                if (!tools.Items.OfType<MenuItem>().Any(item => Equals(item.Header, settingsLabel)) ||
                    !vault.Items.OfType<MenuItem>().Any(item => Equals(item.Header, manageLabel)))
                    throw new InvalidOperationException("The open window did not switch its settings and vault menu labels.");

                if (tools.Items.OfType<MenuItem>().Any(item => Equals(item.Header, App.Text("HostKeys"))))
                    throw new InvalidOperationException("The SSH host-key command remained in Tools.");
                var maintenance = OpenMaintenanceForTest(window);
                if (!ReferenceEquals(maintenance, OpenMaintenanceForTest(window)))
                    throw new InvalidOperationException("Opening Maintenance again did not activate the existing tab.");
                foreach (var (section, first, second) in new[]
                {
                    ("RegisterFileType", "AssociationRegister", "AssociationUnregister"),
                    ("ManageProfileTrust", "RemoveIndividualTrust", "RemoveAllTrust"),
                    ("MacroManageTrust", "RemoveIndividualTrust", "RemoveAllTrust"),
                    ("ManageApplicationSettings", "ArchiveBackup", "ArchiveRestore"),
                })
                {
                    var primary = MaintenanceActionButton(maintenance, section, first);
                    var secondary = MaintenanceActionButton(maintenance, section, second);
                    if (!ReferenceEquals(primary.Parent, secondary.Parent))
                        throw new InvalidOperationException("Maintenance buttons were not in the same row.");
                }
                OpenSettings(window);
#pragma warning disable WPF0001 // .NET 10 Fluent theme integration.
                var expectedTheme = themeMode == "dark" ? ThemeMode.Dark : themeMode == "light" ? ThemeMode.Light : ThemeMode.System;
                if (app.ThemeMode != expectedTheme)
                    throw new InvalidOperationException("Saving did not update the application theme.");
#pragma warning restore WPF0001
            }
        }
        finally
        {
            await app.SaveSettingsAsync(app.SettingsRevision, new(Language: originalLanguage, Theme: originalTheme));
            window.Close();
        }
    }

    private static RenderTargetBitmap RenderLayout(FrameworkElement root, Brush background)
    {
        var visual = new DrawingVisual();
        using (DrawingContext context = visual.RenderOpen())
        {
            var bounds = new Rect(root.RenderSize);
            context.DrawRectangle(background, null, bounds);
            context.DrawRectangle(new VisualBrush(root), null, bounds);
        }
        var bitmap = new RenderTargetBitmap((int)root.ActualWidth, (int)root.ActualHeight, 96, 96, PixelFormats.Pbgra32);
        bitmap.Render(visual);
        return bitmap;
    }

    private static void RenderLayoutPreview(FrameworkElement root, Brush background, string path)
    {
        var encoder = new PngBitmapEncoder();
        encoder.Frames.Add(BitmapFrame.Create(RenderLayout(root, background)));
        Directory.CreateDirectory(Path.GetDirectoryName(Path.GetFullPath(path))!);
        using var file = File.Create(path);
        encoder.Save(file);
    }

    private static Button TabCloseButton(TabItem item) => ((DockPanel)item.Header).Children.OfType<Button>()
        .Single(button => AutomationProperties.GetName(button) == App.Text("CloseTab"));

    private static void CheckTabHeaderLabels(Window window, TabItem shortTab, TabItem longTab, double expectedWidth)
    {
        var longHeader = (DockPanel)longTab.Header;
        var label = longHeader.Children.OfType<TextBlock>().Single();
        string original = label.Text;
        label.Text = "Production server — 東京リージョンの長い接続プロファイル名";
        try
        {
            var root = (FrameworkElement)window.Content;
            root.UpdateLayout();
            var untrimmed = new TextBlock { Text = label.Text, FontFamily = label.FontFamily, FontSize = label.FontSize };
            untrimmed.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
            var close = TabCloseButton(longTab);
            var shortClose = TabCloseButton(shortTab);
            double closeStart = close.TranslatePoint(new Point(), longTab).X;
            if (Math.Abs(shortTab.ActualWidth - expectedWidth) > 0.5 ||
                Math.Abs(longTab.ActualWidth - expectedWidth) > 0.5 ||
                label.TextTrimming != TextTrimming.CharacterEllipsis || label.ActualWidth <= 0 ||
                label.ActualWidth >= untrimmed.DesiredSize.Width ||
                label.TranslatePoint(new Point(label.ActualWidth, 0), longTab).X > closeStart ||
                Math.Abs(closeStart - shortClose.TranslatePoint(new Point(), shortTab).X) > 0.5 ||
                closeStart + close.ActualWidth > longTab.ActualWidth)
                throw new InvalidOperationException("The headers did not constrain long text and align their close buttons.");

        }
        finally { label.Text = original; }
    }

    private static void CheckMenuDidNotAnimate(ContextMenu menu)
    {
        menu.Dispatcher.Invoke(() => { }, DispatcherPriority.Normal);
        var popup = menu.Parent as Popup;
        var slide = (menu.Template?.FindName("Border", menu) as Border)?.RenderTransform as TranslateTransform;
        if (popup?.PopupAnimation != PopupAnimation.None || slide is not null && (slide.HasAnimatedProperties || slide.Y != 0))
            throw new InvalidOperationException($"The context menu still animated. Parent: {menu.Parent?.GetType().Name}, " +
                $"popup: {popup?.PopupAnimation}, slide: {slide?.HasAnimatedProperties}, offset: {slide?.Y}.");
    }

    private static void CheckTabStripNavigation(Window window, TabControl tabs)
    {
        var root = (FrameworkElement)window.Content;
        Size wide = root.RenderSize;
        var strip = (ScrollViewer)tabs.Template.FindName("tabStripScroller", tabs);
        var listButton = (Button)tabs.Template.FindName("tabListButton", tabs);
        var firstTab = (TabItem)tabs.Items[0];
        if (listButton.TranslatePoint(new Point(listButton.ActualWidth, 0), root).X >
            firstTab.TranslatePoint(new Point(), root).X || !listButton.IsEnabled)
            throw new InvalidOperationException("The tab list button was not available at the start of the strip.");
        ExpectFades(left: false, right: false);
        try
        {
            Layout(new Size(window.MinWidth + 60, wide.Height));
            if (strip.ViewportWidth < firstTab.ActualWidth)
                throw new InvalidOperationException("The split controls and window buttons left no room for a full tab.");
            Layout(new Size(window.MinWidth, wide.Height));
            if (strip.ViewportWidth < firstTab.ActualWidth || strip.ScrollableWidth <= 0 ||
                strip.HorizontalScrollBarVisibility != ScrollBarVisibility.Hidden ||
                strip.ComputedHorizontalScrollBarVisibility == Visibility.Visible)
                throw new InvalidOperationException("The narrow strip did not provide a complete tab and hidden scrolling.");
            ExpectFades(left: false, right: true);

            // A slightly narrower viewport clips both neighbors of the middle tab.
            Layout(new Size(window.MinWidth - 24, wide.Height));
            listButton.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, listButton));
            ContextMenu menu = listButton.ContextMenu;
            try
            {
                MenuItem[] entries = menu.Items.OfType<MenuItem>().ToArray();
                if (!menu.IsOpen || !entries.Select(item => item.Header).SequenceEqual(
                    new[] { App.Text("Settings"), App.Text("HighlightSets"), App.Text("ProfileCatalog") }) ||
                    !entries[0].IsChecked || entries.Skip(1).Any(item => item.IsChecked))
                    throw new InvalidOperationException("The tab list did not include every tab in order and mark the active tab.");
                CheckMenuDidNotAnimate(menu);
                entries[^1].RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent, entries[^1]));
            }
            finally { menu.IsOpen = false; }
            if (tabs.SelectedIndex != 2) throw new InvalidOperationException("The tab list did not select the hidden tab.");
            ExpectFades(left: true, right: false);

            tabs.SelectedIndex = 0;
            ExpectFades(left: false, right: true);
            tabs.SelectedIndex = 1;
            ExpectFades(left: true, right: true);
        }
        finally
        {
            tabs.SelectedIndex = 0;
            Layout(wide);
        }
        ExpectFades(left: false, right: false);

        void Layout(Size size)
        {
            root.Measure(size);
            root.Arrange(new Rect(size));
            root.UpdateLayout();
        }

        void ExpectFades(bool left, bool right)
        {
            root.UpdateLayout();
            root.Dispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
            root.UpdateLayout();
            var stops = (strip.OpacityMask as LinearGradientBrush)?.GradientStops;
            if ((stops?[0].Color.A == 0) != left || (stops?[^1].Color.A == 0) != right)
                throw new InvalidOperationException($"Unexpected tab strip fade at {strip.HorizontalOffset} of {strip.ScrollableWidth}.");
        }

    }

    private static void MessageBoxesUseTheApplicationThemeAndSafeDefault(App app)
    {
#pragma warning disable WPF0001 // WPF Fluent theme integration.
        ThemeMode previous = app.ThemeMode;
        try
        {
            (Color darkBackground, Color darkForeground) = Measure(ThemeMode.Dark);
            (Color lightBackground, Color lightForeground) = Measure(ThemeMode.Light);
            if (darkBackground.R >= darkForeground.R || lightBackground.R <= lightForeground.R ||
                darkBackground.R >= lightBackground.R)
                throw new InvalidOperationException("The confirmation window did not use the selected theme.");
        }
        finally { app.ThemeMode = previous; }

        (Color Background, Color Foreground) Measure(ThemeMode mode)
        {
            app.ThemeMode = mode;
            var dialog = ThemedMessageBox.Create(null, "Confirmation", "TabTty", MessageBoxButton.YesNo,
                MessageBoxImage.Warning, MessageBoxResult.No, _ => { });
            try
            {
                var layout = (DialogLayout)dialog.Content;
                Button no = layout.Actions.Children.OfType<Button>().Single(button => Equals(button.Content, App.Text("No")));
                if (!no.IsDefault || !no.IsCancel || dialog.ThemeMode != mode)
                    throw new InvalidOperationException("The confirmation did not preserve its negative default.");
                return (((SolidColorBrush)dialog.Background).Color, ((SolidColorBrush)dialog.Foreground).Color);
            }
            finally { dialog.Close(); }
        }
#pragma warning restore WPF0001
    }

    private static async Task DisconnectedTabsRespectSettingsAndBulkClose(App app, string settingsPath)
    {
        RecordingDefaults originalLogDefaults = app.LogDefaults;
        var host = new MainWindow(app);
        var finalHost = new MainWindow(app) { ShowActivated = false, ShowInTaskbar = false };
        var terminals = new List<TerminalTab>();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        int port = ((IPEndPoint)listener.LocalEndpoint).Port;
        string profile = Path.Combine(Path.GetDirectoryName(settingsPath)!, "auto-close.ttty");
        try
        {
            await ConnectionProfile.CreateTelnet("Close test", "127.0.0.1", port).SaveNewAsync(profile, deadline.Token);
            var tabs = (TabControl)host.FindName("tabs");
            OpenSettings(host);
            var form = (FormView)tabs.SelectedContent;
            var autoClose = FindControls<CheckBox>(form).First();
            var languageChoice = SettingsChoice(form, "Language");
            if (autoClose.IsChecked != true || app.LanguageChoice != "system" || languageChoice.SelectedId != "system")
                throw new InvalidOperationException("Settings did not default to system language and automatic closure.");

            using (TcpClient firstPeer = await Connect(host))
            {
                firstPeer.Client.Shutdown(SocketShutdown.Send);
                await terminals[^1].Completion.WaitAsync(deadline.Token);
                while (tabs.Items.Count != 1) await Task.Delay(15, deadline.Token);
                if (tabs.Items.Count != 1 || !terminals[^1].IsDisconnected)
                    throw new InvalidOperationException("Default settings did not close a disconnected tab.");
            }

            var navigation = FindControls<ListBox>(form).Single();
            var save = FindControls<Button>(form).Single(button => Equals(button.Content, App.Text("Save")));
            navigation.SelectedItem = navigation.Items.OfType<ListBoxItem>().Single(item => Equals(item.Tag, "SettingsLogNaming"));
            TextBox LogField(string key) => FindControls<TextBox>(form).Single(field =>
                AutomationProperties.GetLabeledBy(field) is Label { Content: TextBlock label } && label.Text == App.Text(key));
            var logDirectory = LogField("DefaultLogDirectory");
            var logTemplate = LogField("DefaultLogFilenameTemplate");
            var macroTemplate = LogField("DefaultMacroLogFilenameTemplate");
            if (new RecordingDefaults(logDirectory.Text, logTemplate.Text, macroTemplate.Text) != RecordingDefaults.BuiltIn)
                throw new InvalidOperationException("The separate log filename defaults were missing.");
            logDirectory.Text = "Archive";
            logTemplate.Text = "<cpname>_<uuid>";
            macroTemplate.Text = "<macroname>-<cpname>_<serial:1,3>";
            navigation.SelectedIndex = 2;
            autoClose.IsChecked = false;
            save.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, save));
            while (form.IsBusy) await Task.Delay(15, deadline.Token);
            using (var saved = System.Text.Json.JsonDocument.Parse(File.ReadAllBytes(settingsPath)))
                if (app.AutoCloseDisconnectedTabs || saved.RootElement.GetProperty("autoCloseDisconnectedTabs").GetBoolean() ||
                    app.LogDefaults != new RecordingDefaults(logDirectory.Text, logTemplate.Text, macroTemplate.Text) ||
                    saved.RootElement.GetProperty("defaultLogDirectory").GetString() != "Archive" ||
                    saved.RootElement.GetProperty("defaultMacroLogFilenameTemplate").GetString() != macroTemplate.Text ||
                    saved.RootElement.GetProperty("language").GetString() != "system")
                    throw new InvalidOperationException("Saving settings did not preserve the disabled override and system language choice.");

            for (int index = 0; index < 2; index++)
            {
                using TcpClient peer = await Connect(host);
                CheckTabHeader((TabItem)tabs.SelectedItem, disconnected: false);
                peer.Client.Shutdown(SocketShutdown.Send);
                await terminals[^1].Completion.WaitAsync(deadline.Token);
                CheckTabHeader((TabItem)tabs.SelectedItem, disconnected: true);
            }
            TerminalTab[] disconnected = terminals.Skip(1).ToArray();
            if (tabs.Items.Count != 3 || disconnected.Any(terminal => !terminal.IsDisconnected))
                throw new InvalidOperationException("Disabling auto-close did not retain disconnected tabs.");

            using TcpClient activePeer = await Connect(host);
            TerminalTab active = terminals[^1];
            navigation.SelectedIndex = 2;
            autoClose.IsChecked = true;
            logTemplate.Text = "<cpname>_<datetime:yyyy-MM-dd_HH-mm-ss-ffffff>";
            navigation.SelectedIndex = 0;
            var themeChoice = SettingsChoice(form, "Theme");
            themeChoice.SelectedId = "dark";
            save.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, save));
            while (form.IsBusy) await Task.Delay(15, deadline.Token);
            using (var saved = System.Text.Json.JsonDocument.Parse(File.ReadAllBytes(settingsPath)))
                if (!app.AutoCloseDisconnectedTabs || !saved.RootElement.GetProperty("autoCloseDisconnectedTabs").GetBoolean() ||
                    app.LogDefaults.ProfileTemplate != logTemplate.Text ||
                    saved.RootElement.GetProperty("defaultLogFilenameTemplate").GetString() != logTemplate.Text ||
                    app.ThemeChoice != "dark" ||
                    tabs.Items.Count != 4 || form.HasUnsavedChanges)
                    throw new InvalidOperationException("Saving auto-close did not persist the preference or removed existing tabs.");

            var failed = new TerminalTab(Path.Combine(Path.GetDirectoryName(profile)!, "missing.ttty"));
            terminals.Add(failed);
            host.AddTerminalTab(failed);
            failed.Start();
            await failed.Completion.WaitAsync(deadline.Token);
            CheckTabHeader((TabItem)tabs.SelectedItem, disconnected: false, caption: "missing", warning: "ConnectionAttemptFailed");

            using var source = new HwndSource(new HwndSourceParameters("TabTty context menu test")
            {
                WindowStyle = unchecked((int)0x80000000), Width = 1650, Height = 420,
            });
            var root = (FrameworkElement)host.Content;
            host.Content = null;
            source.RootVisual = root;
            source.AddHook(host.HandleWindowMessage);
            root.UpdateLayout();
            var strip = (Border)tabs.Template.FindName("tabStripRow", tabs);
            ContextMenu menu = strip.ContextMenu;
            menu.Opacity = 0;
            var command = (MenuItem)menu.Items[0];
            Point rightClick = strip.PointToScreen(new Point(strip.ActualWidth - 20, 20));
            int position = ((int)rightClick.X & 0xffff) | ((int)rightClick.Y << 16);
            if (!PostMessage(source.Handle, 0x00a5, 2, position)) // WM_NCRBUTTONUP, HTCAPTION
                throw new InvalidOperationException("The tab bar right-click could not be posted.");
            await host.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle, deadline.Token);
            if (!menu.IsOpen || !command.IsEnabled || !Equals(command.Header, App.Text("CloseDisconnectedTabs")))
                throw new InvalidOperationException("The tab bar right-click did not offer to close disconnected tabs.");
            command.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent, command));
            menu.IsOpen = false;
            while (tabs.Items.Count > 2) await Task.Delay(15, deadline.Token);
            if (!tabs.Items.OfType<TabItem>().Select(item => item.Content).SequenceEqual(new object[] { form, active }) ||
                !active.IsRunning)
                throw new InvalidOperationException("Bulk closure did not close the failed tab while preserving the editor and active session.");

            tabs.SelectedItem = tabs.Items.OfType<TabItem>().Single(item => item.Content == active);
            root.UpdateLayout();
            var header = (DockPanel)((TabItem)tabs.SelectedItem).Header;
            var headerHit = root.InputHitTest(header.TranslatePoint(new Point(30, 10), root));
            InputManager.Current.ProcessInput(new KeyEventArgs(Keyboard.PrimaryDevice, source, Environment.TickCount, Key.Apps)
            {
                RoutedEvent = Keyboard.KeyUpEvent,
                Source = headerHit,
            });
            await host.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle, deadline.Token);
            if (header.ContextMenu is not { IsOpen: true } terminalMenu ||
                !terminalMenu.Items.OfType<MenuItem>().Any(item => Equals(item.Header, App.Text("BroadcastInput"))))
                throw new InvalidOperationException("The terminal header did not open its broadcast context menu.");
            terminalMenu.IsOpen = false;

            activePeer.Client.Shutdown(SocketShutdown.Send);
            await active.Completion.WaitAsync(deadline.Token);
            while (tabs.Items.Count != 1) await Task.Delay(15, deadline.Token);
            if (tabs.Items.Count != 1 || !active.IsDisconnected)
                throw new InvalidOperationException("Auto-close did not remove the tab after disconnect.");

            finalHost.Show();
            using TcpClient lastPeer = await Connect(finalHost);
            lastPeer.Client.Shutdown(SocketShutdown.Send);
            await terminals[^1].Completion.WaitAsync(deadline.Token);
            var finalTabs = (TabControl)finalHost.FindName("tabs");
            var welcome = (FrameworkElement)finalHost.FindName("welcomePanel");
            while (finalTabs.HasItems) await Task.Delay(15, deadline.Token);
            if (!finalHost.IsVisible || finalHost.IsClosing || !welcome.IsVisible)
                throw new InvalidOperationException("Auto-close did not return the window to its welcome screen.");

            OpenSettings(finalHost);
            if (finalTabs.SelectedItem is not TabItem settingsTab || welcome.IsVisible)
                throw new InvalidOperationException("The empty window could not open a new tab.");
            var closeSettings = TabCloseButton(settingsTab);
            closeSettings.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            if (finalTabs.HasItems || !finalHost.IsVisible || finalHost.IsClosing || !welcome.IsVisible)
                throw new InvalidOperationException("Closing the final settings tab did not keep the window open.");

            using (TcpClient brokenPeer = await Connect(finalHost))
            {
                brokenPeer.Client.LingerState = new LingerOption(true, 0);
                brokenPeer.Close();
            }
            await terminals[^1].Completion.WaitAsync(deadline.Token);
            if (finalTabs.Items.Count != 1 || terminals[^1].ConnectionWarning != "ConnectionLost")
                throw new InvalidOperationException("A connection reset was not retained with a warning when automatic closure was enabled.");
            CheckTabHeader((TabItem)finalTabs.SelectedItem, disconnected: false, warning: "ConnectionLost");
            var closeBrokenTab = TabCloseButton((TabItem)finalTabs.SelectedItem);
            closeBrokenTab.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            while (finalTabs.HasItems) await Task.Delay(15, deadline.Token);

            finalHost.Close();
            if (finalHost.IsVisible)
                throw new InvalidOperationException("An explicit window close did not close the empty window.");
        }
        finally
        {
            foreach (TerminalTab terminal in terminals) terminal.Disconnect();
            await Task.WhenAll(terminals.Select(terminal => terminal.Completion)).WaitAsync(TimeSpan.FromSeconds(5));
            host.Close();
            if (!finalHost.IsClosing) finalHost.Close();
            if (app.LogDefaults != originalLogDefaults)
                await app.SaveSettingsAsync(app.SettingsRevision, new(LogDirectory: originalLogDefaults.Directory, LogTemplate: originalLogDefaults.ProfileTemplate, MacroLogTemplate: originalLogDefaults.MacroTemplate));
        }

        static void CheckTabHeader(TabItem tab, bool disconnected, string caption = "auto-close", string? warning = null)
        {
            var header = (DockPanel)tab.Header;
            var icon = header.Children.OfType<System.Windows.Shapes.Path>().Single(path => path.Name == "DisconnectedIndicator");
            var label = header.Children.OfType<TextBlock>().Single();
            var warningIcon = header.Children.OfType<Border>().Single();
            string description = warning is not null ? $"({App.Text(warning)}) {caption}"
                : disconnected ? $"({App.Text("Disconnected")}) {caption}" : caption;
            if (icon.Visibility != (disconnected ? Visibility.Visible : Visibility.Collapsed) ||
                warningIcon.Visibility != (warning is not null ? Visibility.Visible : Visibility.Collapsed) ||
                label.Text != caption || !Equals(tab.ToolTip, description) ||
                AutomationProperties.GetName(tab) != description)
                throw new InvalidOperationException("The tab header did not match the connection state.");
        }

        async Task<TcpClient> Connect(MainWindow window)
        {
            var terminal = new TerminalTab(profile);
            terminals.Add(terminal);
            window.AddTerminalTab(terminal);
            var connected = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            terminal.Connected += _ => connected.TrySetResult();
            terminal.Start();
            TcpClient peer = await listener.AcceptTcpClientAsync(deadline.Token);
            try
            {
                await connected.Task.WaitAsync(deadline.Token);
                return peer;
            }
            catch
            {
                peer.Dispose();
                throw;
            }
        }
    }

    private static async Task CheckTelnetProfileAddresses()
    {
        foreach (string host in new[] { "localhost", "127.0.0.1", "::1" })
        {
            await TerminalReceivesWhilePresentationIsPaused(verifyNativeResidency: true, host);
            Console.WriteLine($"PASS Telnet profile {host}");
        }
    }

    private static async Task<TerminalSnapshot?> FirstRestoredFrameAsync(TerminalSurface surface,
        TabControl tabs, TabItem sessionTab, CancellationToken token)
    {
        var first = new TaskCompletionSource<TerminalSnapshot?>(TaskCreationOptions.RunContinuationsAsynchronously);
        void Painted()
        {
            if (surface.IsPresentationActive) first.TrySetResult(surface.Snapshot);
        }
        surface.ViewportRendered += Painted;
        try
        {
            tabs.SelectedItem = sessionTab;
            tabs.UpdateLayout();
            return await first.Task.WaitAsync(token);
        }
        finally { surface.ViewportRendered -= Painted; }
    }

    private static async Task TerminalReceivesWhilePresentationIsPaused(bool verifyNativeResidency, string peerHost = "127.0.0.1")
    {
        long initialModels = Interlocked.Read(ref NativeTerminalCoreDiagnostics.CreatedModels);
        long initialFedBytes = Interlocked.Read(ref NativeTerminalCoreDiagnostics.FedBytes);
        string directory = Directory.CreateTempSubdirectory("TabTty-presentation-test-").FullName;
        string path = Path.Combine(directory, "recording.ttty");
        using var listener = new TcpListener(peerHost == "::1" ? IPAddress.IPv6Loopback : IPAddress.Loopback, 0);
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        var terminal = new TerminalTab(path);
        var sessionTab = new TabItem { Content = terminal };
        var otherTab = new TabItem { Content = new TextBlock() };
        var tabs = new TabControl();
        tabs.Items.Add(sessionTab);
        tabs.Items.Add(otherTab);
        var host = new Window { Content = tabs, Width = 640, Height = 360, ShowActivated = false, ShowInTaskbar = false };
        var surface = FindControls<TerminalSurface>(terminal).Single();
        using var received = new MemoryStream();

        try
        {
            listener.Start();
            int port = ((IPEndPoint)listener.LocalEndpoint).Port;
            await ConnectionProfile.CreateTelnet("Presentation test", peerHost, port, recordRaw: true,
                    recordText: true, recordTerminal: verifyNativeResidency)
                .SaveNewAsync(path, deadline.Token);
            host.Show();
            terminal.Start();
            using TcpClient peer = await listener.AcceptTcpClientAsync(deadline.Token);
            NetworkStream wire = peer.GetStream();
            await wire.ReadExactlyAsync(new byte[15], deadline.Token);
            string textLog = Directory.EnumerateFiles(directory, "*.log", SearchOption.AllDirectories).Single();
            string rawLog = Directory.EnumerateFiles(directory, "*.raw.tttylog", SearchOption.AllDirectories).Single();

            if (verifyNativeResidency)
            {
                await WaitUntilAsync(() => terminal.InputSession is not null);
                var connected = terminal.InputSession ?? throw new InvalidOperationException("The tab has no connected input session.");
                await connected.SetLocalEchoAsync("off", deadline.Token);
                try
                {
                    await connected.DeliverInputAsync(new(TerminalInputKind.Text, "unsent\ud800"), deadline.Token);
                    throw new InvalidOperationException("Malformed Unicode reached the terminal transport.");
                }
                catch (EncoderFallbackException) { }
                await connected.DeliverInputAsync(new(TerminalInputKind.Text, "入力"), deadline.Token);
                byte[] sent = new byte["入力"u8.Length];
                await wire.ReadExactlyAsync(sent, deadline.Token);
                if (!sent.AsSpan().SequenceEqual("入力"u8))
                    throw new InvalidOperationException("The peer did not receive the expected UTF-8 input bytes.");
                await connected.SetLocalEchoAsync("followRemote", deadline.Token);
                var composition = new TextComposition(InputManager.Current, surface, "変換", TextCompositionAutoComplete.Off);
                surface.RaiseEvent(new TextCompositionEventArgs(Keyboard.PrimaryDevice, composition)
                    { RoutedEvent = TextCompositionManager.PreviewTextInputStartEvent });
                var result = new TextCompositionEventArgs(Keyboard.PrimaryDevice, composition)
                    { RoutedEvent = TextCompositionManager.PreviewTextInputEvent };
                surface.RaiseEvent(result);
                if (result.Handled)
                    throw new InvalidOperationException("The terminal intercepted the IME result before WPF could finish the composition.");
                byte[] composed = new byte["変換"u8.Length];
                await wire.ReadExactlyAsync(composed, deadline.Token);
                if (!composed.AsSpan().SequenceEqual("変換"u8))
                    throw new InvalidOperationException("The WPF composition did not send the committed UTF-8 bytes.");
                await WaitForLineAsync("変換");
            }

            string visibleLine = verifyNativeResidency ? "visible 表示" : "visible";
            const string query = "!![[DSR:5]]!!";
            string expectedText = "";
            if (verifyNativeResidency)
            {
                await SendOutputAsync("\rABCD\r\u001b[2G\u001b[2P\u001b[2@Z\r\n");
                await WaitForLineAsync("AZ D");
                expectedText = "\rABCD\r!![[CHA:2]]!!!![[DCH:2]]!!!![[ICH:2]]!!Z\r\n" + query +
                    "!![[OSC:0,\"Presentation test\",end=BEL]]!!!![[SM:?2004]]!!";
            }
            await SendOutputAsync((verifyNativeResidency ? "\u001b]0;Presentation test\u0007\u001b[?2004h" : "") + visibleLine + "\r\n");
            await WaitForLineAsync(visibleLine);
            expectedText += visibleLine + "\r\n" + query;

            SystemCommands.MinimizeWindow(host);
            await WaitUntilAsync(() => host.WindowState == WindowState.Minimized);
            expectedText += "minimizex!![[BS]]!!d\r\n" + query;
            await CheckPausedAsync("minimizex\bd\r\n", expectedText);
            SystemCommands.RestoreWindow(host);
            await WaitForLineAsync("minimized");

            tabs.SelectedItem = otherTab;
            host.UpdateLayout();
            expectedText += "!![[SGR:32]]!!background!![[SGR:0]]!!\r\n" + query;
            await CheckPausedAsync("\u001b[32mbackground\u001b[0m\r\n", expectedText);
            var oldView = surface.Snapshot;
            var restored = await FirstRestoredFrameAsync(surface, tabs, sessionTab, deadline.Token);
            if (ReferenceEquals(restored, oldView) || restored?.Contains("background") != true)
                throw new InvalidOperationException("The restored tab drew stale output before the pending snapshot.");
            await WaitForLineAsync("background");

            // Hide after capture but before presentation, even when the native
            // viewport is ready in the same dispatcher turn.
            var session = terminal.InputSession!;
            tabs.SelectedItem = otherTab;
            host.UpdateLayout();
            await SendOutputAsync("before-hide\r\n");
            expectedText += "before-hide\r\n" + query;
            var hidden = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            void HideAfterCapture()
            {
                tabs.SelectedItem = otherTab;
                host.UpdateLayout();
                hidden.TrySetResult();
            }
            terminal.SnapshotAcquired += HideAfterCapture;
            try
            {
                tabs.SelectedItem = sessionTab;
                host.UpdateLayout();
                await hidden.Task.WaitAsync(deadline.Token);
            }
            finally { terminal.SnapshotAcquired -= HideAfterCapture; }
            var prior = session.GetOutputAsync(deadline.Token).GetAwaiter().GetResult();
            if (!prior.Contains("before-hide") || surface.Snapshot!.Contains("before-hide") || !terminal.HasPendingFrame)
                throw new InvalidOperationException("Expected an outstanding viewport update.");
            byte[] late = "before-restore\r\n"u8.ToArray();
            received.Write(late);
            expectedText += "before-restore\r\n";
            wire.Write(late);
            if (!SpinWait.SpinUntil(() => session.ReceivedPayloadBytes >= received.Length, 3000) ||
                !session.GetOutputAsync(deadline.Token).GetAwaiter().GetResult().Contains("before-restore"))
                throw new InvalidOperationException("Output was not committed before restoring the tab.");
            restored = await FirstRestoredFrameAsync(surface, tabs, sessionTab, deadline.Token);
            if (restored?.Contains("before-restore") != true)
                throw new InvalidOperationException("A capture started before hiding satisfied a later restore.");

            SystemCommands.MinimizeWindow(host);
            await WaitUntilAsync(() => host.WindowState == WindowState.Minimized);
            expectedText += "final line" + query;
            await CheckPausedAsync("final line", expectedText);
            if (verifyNativeResidency)
            {
                expectedText += "!![[SM:?1049]]!!ALT\r\n!![[RM:?1049]]!!" + query;
                await CheckPausedAsync("\u001b[?1049hALT\r\n\u001b[?1049l", expectedText);
            }
            peer.Client.Shutdown(SocketShutdown.Send);
            await terminal.Completion.WaitAsync(deadline.Token);
            byte[] textBytes = await File.ReadAllBytesAsync(textLog, deadline.Token);
            if (!textBytes.AsSpan().StartsWith(Encoding.Unicode.Preamble) ||
                !textBytes.AsSpan(2).SequenceEqual(Encoding.Unicode.GetBytes(expectedText)))
                throw new InvalidOperationException("Expected one UTF-16 LE BOM and the complete Text recording.");
            string log = Directory.EnumerateFiles(directory, "*.raw.tttylog", SearchOption.AllDirectories).Single();
            byte[] recorded = await File.ReadAllBytesAsync(log, deadline.Token);
            if (!recorded.AsSpan().SequenceEqual(received.ToArray()))
                throw new InvalidOperationException("The raw log did not retain all received bytes.");

            if (verifyNativeResidency)
            {
                string terminalLog = Directory.EnumerateFiles(directory, "*.term.tttylog", SearchOption.AllDirectories).Single();
                string operations = await File.ReadAllTextAsync(terminalLog, deadline.Token);
                if (!operations.StartsWith("AZ D", StringComparison.Ordinal) ||
                    !operations.Contains("background", StringComparison.Ordinal) ||
                    !operations.Contains("ALT", StringComparison.Ordinal) ||
                    operations.Contains("入力", StringComparison.Ordinal) ||
                    operations.Contains("\u001b[5n", StringComparison.Ordinal))
                    throw new InvalidOperationException("The Terminal log did not preserve only committed local echo and display operations.");
                if (Interlocked.Read(ref NativeTerminalCoreDiagnostics.CreatedModels) - initialModels != 1 ||
                    Interlocked.Read(ref NativeTerminalCoreDiagnostics.FedBytes) <= initialFedBytes)
                    throw new InvalidOperationException("The naturally sized terminal did not stay native through startup, minimize, restore, and tab switching.");
            }

            tabs.Items.Remove(sessionTab);
            sessionTab.Content = null;
            var destination = new Window { Content = terminal, Width = 640, Height = 360, ShowActivated = false, ShowInTaskbar = false };
            try
            {
                destination.Show();
                await WaitForLineAsync("final line");
                foreach (string line in new[] { visibleLine, "minimized", "background", "final line" })
                    if (surface.Snapshot?.Contains(line) != true)
                        throw new InvalidOperationException("The restored terminal lost retained output: " + line);
            }
            finally { destination.Close(); }

            async Task SendOutputAsync(string output)
            {
                byte[] payload = Encoding.UTF8.GetBytes(output + "\u001b[5n");
                received.Write(payload);
                await wire.WriteAsync(payload, deadline.Token);
                var reply = new byte[4];
                await wire.ReadExactlyAsync(reply, deadline.Token);
                Equal(Encoding.ASCII.GetString(reply), "\u001b[0n");
                if (verifyNativeResidency)
                {
                    await WaitUntilAsync(() =>
                    {
                        using var stream = new FileStream(rawLog, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
                        return stream.Length == received.Length;
                    });
                }
            }

            async Task CheckPausedAsync(string output, string expectedText)
            {
                TerminalSnapshot? before = surface.Snapshot;
                await SendOutputAsync(output);
                await Task.Delay(250, deadline.Token);
                while (true)
                {
                    using var reader = new StreamReader(new FileStream(textLog, FileMode.Open, FileAccess.Read, FileShare.ReadWrite));
                    string actual = await reader.ReadToEndAsync(deadline.Token);
                    if (actual == expectedText) break;
                    if (!expectedText.StartsWith(actual, StringComparison.Ordinal)) Equal(actual, expectedText);
                    await Task.Delay(50, deadline.Token);
                }
                if (!ReferenceEquals(before, surface.Snapshot))
                    throw new InvalidOperationException("The hidden terminal display was updated while receiving output.");
            }

            async Task WaitForLineAsync(string line)
            {
                try { await WaitUntilAsync(() => surface.Snapshot?.Contains(line) == true); }
                catch (OperationCanceledException exception)
                {
                    string rows = string.Join(" | ", surface.Snapshot?.Take(6) ?? []);
                    throw new InvalidOperationException($"Expected terminal row '{line}'. Visible={surface.IsPresentationActive}, status={terminal.ConnectionStatus}, rows={rows}", exception);
                }
            }

            async Task WaitUntilAsync(Func<bool> condition)
            {
                while (!condition())
                    await Task.Delay(20, deadline.Token);
            }
        }
        finally
        {
            terminal.Disconnect();
            await terminal.Completion.WaitAsync(TimeSpan.FromSeconds(5));
            host.Close();
            Directory.Delete(directory, recursive: true);
        }
    }

    private static async Task TerminalSendsSpacesAndSwitchesTabsAfterDisconnect()
    {
        string directory = Path.Combine(AppContext.BaseDirectory, "input-test-" + Guid.NewGuid().ToString("N"));
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        listener.Start();
        string path = Path.Combine(directory, "input.ttty");
        int port = ((IPEndPoint)listener.LocalEndpoint).Port;
        try
        {
            await ConnectionProfile.CreateTelnet("Input test", "127.0.0.1", port).SaveNewAsync(path, deadline.Token);
            var tab = new TerminalTab(path);
            Equal(tab.TabCaption, "input");
            string caption = tab.TabCaption;
            tab.CaptionChanged += () => caption = tab.TabCaption;
            var connected = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            tab.Connected += _ => connected.TrySetResult();
            tab.Start();
            try
            {
                using TcpClient peer = await listener.AcceptTcpClientAsync(deadline.Token);
                NetworkStream wire = peer.GetStream();
                await wire.ReadExactlyAsync(new byte[15], deadline.Token);
                await connected.Task.WaitAsync(deadline.Token);
                Equal(caption, "input");

                var surface = FindControls<TerminalSurface>(tab).Single();
                var scroller = surface.Scroller;
                using var window = new HwndSource(new HwndSourceParameters("TabTty keyboard test")
                {
                    WindowStyle = unchecked((int)0x90000000), // WS_POPUP | WS_VISIBLE
                    ExtendedWindowStyle = 0x80, // WS_EX_TOOLWINDOW
                    PositionX = -32000, PositionY = -32000, Width = 640, Height = 360,
                });
                window.RootVisual = tab;
                tab.UpdateLayout();
                var input = (TextBox)VisualTreeHelper.GetChild(surface, 0);
                InputMethod.SetIsInputMethodEnabled(input, false);
                if (!surface.Focus() || !input.IsKeyboardFocused)
                    throw new InvalidOperationException("The terminal input control did not receive keyboard focus.");

                foreach (char letter in "sudo") await PostInput(0x0102, letter, 1); // WM_CHAR
                await PostKey(0x20, 0x39); // VK_SPACE
                foreach (char letter in "-i") await PostInput(0x0102, letter, 1);
                await PostKey(0x0D, 0x1C); // VK_RETURN

                var command = new List<byte>();
                var next = new byte[1];
                while (command.Count < 20)
                {
                    await wire.ReadExactlyAsync(next, deadline.Token);
                    if (next[0] == 13) break;
                    command.Add(next[0]);
                }
                Equal(Encoding.ASCII.GetString(command.ToArray()), "sudo -i");
                peer.Client.Shutdown(SocketShutdown.Send);
                await tab.Completion.WaitAsync(deadline.Token);
                Equal(caption, "input");
                await CheckTabSwitchingAfterDisconnect();

                async Task CheckTabSwitchingAfterDisconnect()
                {
                    var host = new MainWindow((App)Application.Current);
                    try
                    {
                        host.OpenForm("Settings", _ => { });
                        host.OpenForm("ProfileCatalog", _ => { });
                        var tabs = (TabControl)host.FindName("tabs");
                        var disconnected = (TabItem)tabs.SelectedItem;
                        window.RootVisual = null;
                        disconnected.Content = tab;
                        var root = (FrameworkElement)host.Content;
                        host.Content = null;
                        window.SizeToContent = SizeToContent.WidthAndHeight;
                        root.Width = 1000;
                        root.Height = 360;
                        window.RootVisual = root;
                        window.AddHook(host.HandleWindowMessage);
                        root.UpdateLayout();
                        var other = (TabItem)tabs.Items[0];
                        var headerPoint = ((DockPanel)other.Header).TranslatePoint(new Point(36, 12), root);
                        if (root.InputHitTest(headerPoint) is not UIElement hit ||
                            !System.Windows.Shell.WindowChrome.GetIsHitTestVisibleInChrome(hit))
                            throw new InvalidOperationException("Windows treats the tab header as a draggable caption after disconnect.");
                        if (System.Windows.Shell.WindowChrome.GetIsHitTestVisibleInChrome((FormView)other.Content))
                            throw new InvalidOperationException("Tab content inherited the header's chrome hit testing.");
                        if (!surface.Focus() || !input.IsKeyboardFocused)
                            throw new InvalidOperationException("The disconnected terminal did not receive focus before the click.");
                        hit.RaiseEvent(new MouseButtonEventArgs(Mouse.PrimaryDevice, Environment.TickCount, MouseButton.Left)
                        {
                            RoutedEvent = Mouse.MouseDownEvent,
                        });
                        if (tabs.SelectedItem != other)
                            throw new InvalidOperationException("Clicking another tab after disconnect did not select it.");
                        tabs.SelectedItem = disconnected;
                        root.UpdateLayout();
                        var add = (Button)tabs.Template.FindName("newTabButton", tabs);
                        var menu = (Button)host.FindName("menuButton");
                        double afterAdd = add.TranslatePoint(new Point(add.ActualWidth, 0), root).X;
                        double beforeMenu = menu.TranslatePoint(new Point(), root).X;
                        await WheelAt(disconnected.TranslatePoint(new Point(40, 16), root), -120, expected: 0);
                        var gap = new Point((afterAdd + beforeMenu) / 2, 21);
                        await WheelAt(gap, 120, expected: 1);
                        await WheelAt(new Point(80, 200), -120, expected: 1);
                        await WheelAt(gap, -60, expected: 1);
                        await WheelAt(gap, -60, expected: 0);

                        async Task WheelAt(Point position, int delta, int expected)
                        {
                            Point screen = root.PointToScreen(position);
                            await PostInput(0x020A, delta << 16, PackPoint(screen)); // WM_MOUSEWHEEL
                            if (tabs.SelectedIndex != expected)
                                throw new InvalidOperationException($"Native wheel at {position} after disconnect selected tab {tabs.SelectedIndex}, expected {expected}.");
                        }
                    }
                    finally
                    {
                        window.RemoveHook(host.HandleWindowMessage);
                        window.RootVisual = null;
                        host.Close();
                    }

                    static int PackPoint(Point point) => ((int)point.X & 0xFFFF) | ((int)point.Y << 16);
                }

                async Task PostKey(int key, int scanCode)
                {
                    int flags = scanCode << 16 | 1;
                    await PostInput(0x0100, key, flags); // WM_KEYDOWN
                    await PostInput(0x0101, key, flags | unchecked((int)0xC0000000)); // WM_KEYUP
                }

                async Task PostInput(uint message, int key, int flags)
                {
                    if (!PostMessage(window.Handle, message, key, flags))
                        throw new InvalidOperationException("Could not post keyboard input to the test window.");
                    await tab.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle, deadline.Token);
                }
            }
            finally
            {
                tab.Disconnect();
                await tab.Completion.WaitAsync(TimeSpan.FromSeconds(5));
            }
        }
        finally
        {
            if (Directory.Exists(directory)) Directory.Delete(directory, recursive: true);
        }
    }

    [DllImport("user32.dll", EntryPoint = "PostMessageW", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool PostMessage(nint window, uint message, nint wParam, nint lParam);

    private static async Task VaultUnlockWaitersShareOneInteraction(string directory)
    {
        int adoptions = 0;
        var interaction = new VaultUnlockInteraction(adopt: _ => adoptions++);
        var pending = new TaskCompletionSource<CredentialVault?>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var detached = new CancellationTokenSource();
        Task<CredentialVault?> first = interaction.WaitAsync(() => pending.Task);
        Task<CredentialVault?> second = interaction.WaitAsync(UnexpectedPrompt);
        Task<CredentialVault?> third = interaction.WaitAsync(UnexpectedPrompt, detached.Token);
        detached.Cancel();
        try { await third; throw new InvalidOperationException("The detached waiter did not cancel."); }
        catch (OperationCanceledException) { }
        pending.SetException(new IOException("unlock failed"));
        foreach (Task<CredentialVault?> waiter in new[] { first, second })
        {
            try { await waiter; throw new InvalidOperationException("The shared unlock failure was lost."); }
            catch (IOException exception) when (exception.Message == "unlock failed") { }
        }
        int prompts = 0;
        if (await interaction.WaitAsync(() =>
            {
                prompts++;
                return Task.FromResult<CredentialVault?>(null);
            }) is not null || prompts != 1)
            throw new InvalidOperationException("A subsequent attempt did not start a new interaction.");

        var verifying = new TaskCompletionSource<CredentialVault?>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var original = interaction.Admit(null, (_, _) => verifying.Task);
        var admitted = interaction.Status;
        try
        {
            await original.ObserveAsync(new CancellationToken(canceled: true));
            throw new InvalidOperationException("The detached observation did not cancel.");
        }
        catch (OperationCanceledException) { }
        if (interaction.Status != admitted)
            throw new InvalidOperationException("Cancelling observation changed the admitted unlock operation.");
        using var joinedObserver = interaction.Admit(null, (_, _) => UnexpectedPrompt());
        verifying.SetResult(null);
        await Task.WhenAll(original.ObserveAsync(), joinedObserver.ObserveAsync());
        if (interaction.IsPending) throw new InvalidOperationException("Completed consumers retained their admission.");

        using var last = new CancellationTokenSource();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var enteredCancellation = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var late = new TaskCompletionSource<CredentialVault?>(TaskCreationOptions.RunContinuationsAsynchronously);
        Task<CredentialVault?> retiring = interaction.WaitAsync(null, async (_, workerLifetime) =>
        {
            using var registration = workerLifetime.Register(() => enteredCancellation.TrySetResult());
            return await late.Task;
        }, last.Token);
        Guid retiredId = interaction.Status.OperationId!.Value;
        last.Cancel();
        try
        {
            await retiring.WaitAsync(deadline.Token);
            throw new InvalidOperationException("The last consumer retained its observation after Stop.");
        }
        catch (OperationCanceledException) when (!deadline.IsCancellationRequested) { }
        await enteredCancellation.Task.WaitAsync(deadline.Token);
        var replacement = new TaskCompletionSource<CredentialVault?>(TaskCreationOptions.RunContinuationsAsynchronously);
        var replacementStarted = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        Task<CredentialVault?> next = interaction.WaitAsync(() =>
        {
            replacementStarted.SetResult();
            return replacement.Task;
        }, deadline.Token);
        if (replacementStarted.Task.IsCompleted || interaction.Status is not { Retiring: true } ||
            interaction.Status.OperationId != retiredId)
            throw new InvalidOperationException("An abandoned native result released its worker before actual completion.");
        string retiredPath = Path.Combine(directory, "retired-unlock.tttykey");
        const string retiredMaster = "fixture master for retired generation";
        using var discarded = await CredentialVault.CreateAsync(retiredPath, retiredMaster.AsMemory(), deadline.Token);
        late.SetResult(discarded);
        await replacementStarted.Task.WaitAsync(deadline.Token);
        if (interaction.Status.OperationId == retiredId || next.IsCompleted || adoptions != 0)
            throw new InvalidOperationException("A late unlock result was delivered to a replacement attempt.");
        try
        {
            await discarded.ListEntriesAsync(deadline.Token);
            throw new InvalidOperationException("A retired native result kept its unlocked vault.");
        }
        catch (ObjectDisposedException) { }
        using var fresh = await CredentialVault.UnlockAsync(retiredPath, retiredMaster.AsMemory(), deadline.Token);
        replacement.SetResult(fresh);
        if (!ReferenceEquals(await next.WaitAsync(deadline.Token), fresh) || adoptions != 1)
            throw new InvalidOperationException("The replacement unlock was not adopted exactly once.");

        static Task<CredentialVault?> UnexpectedPrompt() =>
            throw new InvalidOperationException("Concurrent unlock opened another prompt.");
    }

    private static void MissingTerminalFontUsesAnInstalledFixedPitchFallback()
    {
        var surface = new TerminalSurface();
        surface.ConfigureFont("__TabTty_test_missing_font__", 12);
        if (surface.AutomationFontFamily == "__TabTty_test_missing_font__" || !surface.UsesFontFallback)
            throw new InvalidOperationException("The terminal did not resolve and report its missing primary font.");
    }

    private static void ProfileLocationUsesTheStoredSpelling()
    {
        string path = Path.Combine(AppContext.BaseDirectory, "MixedCase-" + Guid.NewGuid().ToString("N") + ".ttty");
        try
        {
            File.WriteAllText(path, "{}");
            string alternate = Path.Combine(Path.GetDirectoryName(path)!, Path.GetFileName(path).ToLowerInvariant());
            Equal(ProfileLocation.Normalize(alternate), ProfileLocation.Normalize(path));
            Equal(Path.GetFileName(ProfileLocation.Normalize(path)), Path.GetFileName(path));
        }
        finally { File.Delete(path); }
    }

    private static void StoreRecoveryPreservesTheOriginalAndValidatesTheBackup()
    {
        string directory = Path.Combine(AppContext.BaseDirectory, "store-test-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(directory);
        try
        {
            string target = Path.Combine(directory, "state.json");
            string backup = target + ".bak";
            File.WriteAllText(target, "broken original");
            File.WriteAllText(backup, "{\"schemaVersion\":1}");
            JsonStoreRecovery.Restore(target, backup, path =>
            {
                using var parsed = System.Text.Json.JsonDocument.Parse(File.ReadAllBytes(path));
                if (parsed.RootElement.GetProperty("schemaVersion").GetInt32() != 1)
                    throw new InvalidDataException();
            });
            Equal(File.ReadAllText(target), "{\"schemaVersion\":1}");
            Equal(File.ReadAllText(Directory.GetFiles(directory, "*.recovery-*").Single()), "broken original");
            File.WriteAllText(backup, "invalid backup");
            try
            {
                JsonStoreRecovery.Restore(target, backup, path =>
                {
                    using var parsed = System.Text.Json.JsonDocument.Parse(File.ReadAllBytes(path));
                });
                throw new InvalidOperationException("An invalid recovery backup was accepted.");
            }
            catch (System.Text.Json.JsonException) { }
            Equal(File.ReadAllText(target), "{\"schemaVersion\":1}");
        }
        finally { Directory.Delete(directory, recursive: true); }
    }

    private static void WindowPlacementKeepsNormalBoundsInsideChangedWorkAreas()
    {
        Rect small = WindowPlacement.Constrain(new Rect(-1500, -900, 1200, 900), new Rect(100, 20, 400, 260));
        if (small != new Rect(100, 20, 400, 260))
            throw new InvalidOperationException("Window placement did not fit the smaller monitor.");
        Rect normal = WindowPlacement.Constrain(new Rect(5000, 6000, 1000, 700), new Rect(-1920, 0, 1920, 1040));
        if (normal != new Rect(-1000, 340, 1000, 700))
            throw new InvalidOperationException("Window placement did not clamp bounds to the target monitor.");
    }

    private static void ProfileEditorKeepsUnchangedOptionsAndEditsTypedFields(App app)
    {
        var original = ConnectionProfile.CreateTelnet("Test", "localhost", receiveEncoding: "cp932",
            transmitEncoding: "euc-jp", recordText: true);
        using var parsed = System.Text.Json.JsonDocument.Parse(original.ToEditorJson());
        var form = new FormView();
        var editor = new ProfileEditor(form, original, app);
        var navigation = FormNavigation(form);
        var authenticationMenu = navigation.Items.OfType<ListBoxItem>()
            .Single(item => Equals(item.Tag, "ProfileAuthenticationGroup"));
        if (authenticationMenu.Visibility != Visibility.Collapsed)
            throw new InvalidOperationException("Telnet showed SSH authentication in its navigation.");
        ConnectionProfile unchanged = editor.GetDraft();
        Equal(unchanged.ToEditorJson(), original.ToEditorJson());
        ((System.Windows.Controls.TextBox)form.FindName("WaitSeconds")).Text = "45";
        ((System.Windows.Controls.TextBox)form.FindName("LogDirectory")).Text = "SessionLogs";
        var telnet = (StackPanel)form.FindName("telnetFields");
        ((ComboBox)telnet.FindName("EnterSequence")).SelectedValue = "lf";
        ConnectionProfile changed = editor.GetDraft();
        if (changed.Id != original.Id || changed.WaitSeconds != 45 || changed.LogDirectory != "SessionLogs" ||
            changed.Enter != "lf" || changed.TransmitEncoding != "euc-jp")
            throw new InvalidOperationException("The native editor did not preserve and update typed profile fields.");

        ((RadioButton)form.FindName("ProtocolSSH")).IsChecked = true;
        var ssh = (StackPanel)form.FindName("sshFields");
        ((TextBox)ssh.FindName("Host")).Text = "example.test";
        if (authenticationMenu.Visibility != Visibility.Visible)
            throw new InvalidOperationException("Selecting SSH did not make its authentication page available.");
        navigation.SelectedItem = authenticationMenu;
        var authentication = (StackPanel)form.FindName("sshAuthenticationFields");
        ((TextBox)authentication.FindName("SshUsername")).Text = "operator";
        ConnectionProfile sshDraft = editor.GetDraft();
        if (ssh.Visibility != Visibility.Visible || telnet.Visibility != Visibility.Collapsed ||
            sshDraft.Type != "ssh" || sshDraft.SshUsername != "operator" || sshDraft.Port != 22 || sshDraft.Id != original.Id ||
            sshDraft.WaitSeconds != 45 || sshDraft.LogDirectory != "SessionLogs")
            throw new InvalidOperationException("Switching to SSH did not preserve common settings or use SSH defaults.");
        ((RadioButton)form.FindName("ProtocolCOM")).IsChecked = true;
        var serial = (StackPanel)form.FindName("serialFields");
        ((ComboBox)serial.FindName("ComPort")).Text = "COM7";
        ConnectionProfile serialDraft = editor.GetDraft();
        if (serialDraft.Type != "serial" || serialDraft.Serial.PortName != "COM7" || serialDraft.Serial.BaudRate != 9600 ||
            authenticationMenu.Visibility != Visibility.Collapsed || navigation.SelectedIndex != 0)
            throw new InvalidOperationException("Switching to COM did not use the serial fields.");
        ((RadioButton)form.FindName("ProtocolTelnet")).IsChecked = true;
        if (editor.GetDraft().Enter != "lf")
            throw new InvalidOperationException("Switching back to Telnet lost the unsaved Telnet fields.");
    }

    private static void SplitReservationsFollowLiveBranches()
    {
        long before = ApplicationResources.LayoutCache.Used;
        foreach (bool closeFirst in new[] { false, true })
        {
            var original = new Border();
            var added = new Border();
            var tree = new SplitLayout(original);
            tree.Split(original, added, Orientation.Horizontal);
            using (var held = ApplicationResources.LayoutCache.Reserve(128L * 1024 * 1024 - ApplicationResources.LayoutCache.Used))
            {
                try
                {
                    tree.Split(original, new Border(), Orientation.Vertical);
                    throw new InvalidOperationException("A split exceeded the layout budget.");
                }
                catch (ResourceLimitException) { }
                var survivor = closeFirst ? added : original;
                if (!tree.Remove(closeFirst ? original : added))
                    throw new InvalidOperationException("A refused split made the original layout unusable.");
                tree.Split(survivor, new Border(), Orientation.Vertical);
                tree.ReleaseReservations();
            }
            if (ApplicationResources.LayoutCache.Used != before)
                throw new InvalidOperationException("A collapsed split retained its reservation.");
        }

        var single = new Border();
        var first = new Border();
        var second = new Border();
        var nested = new SplitLayout(single);
        nested.Split(single, first, Orientation.Vertical);
        long one = ApplicationResources.LayoutCache.Used;
        nested.Split(first, second, Orientation.Horizontal);
        nested.Remove(single);
        if (ApplicationResources.LayoutCache.Used != one || nested.Views.Count() != 2)
            throw new InvalidOperationException("Collapsing a parent split released a surviving branch.");
        nested.ReleaseReservations();
        if (ApplicationResources.LayoutCache.Used != before)
            throw new InvalidOperationException("Closing the layout retained a split reservation.");
    }

    private static void CheckTerminalText()
    {
        static void Run(Action test)
        {
            test();
            Console.WriteLine($"PASS {test.Method.Name}");
        }

        Run(CopyAndAutomationExcludePaintOnlyRows);
        Run(PageEndpointsFollowRetainedRows);
        Run(PagesUseWholeRowsAcrossSoftWraps);
        Run(TextProviderNavigatesEmptyWrapContinuations);
        Run(CaretStaysCollapsedAcrossReflow);
        Run(SearchEndsInsideTheRequestedRow);
        Run(RepeatedSnapshotsKeepLineEndpoints);
        Run(WrapBoundariesRemainOrdered);
        Run(CaretInErasedSuffixKeepsItsColumn);
        Run(LineEndpointsSurviveWidthRoundTrips);
        Run(UnsuccessfulMovesPreserveTheRange);
        Run(HeightChangesKeepTheCaretOnItsEmptyRow);
        Run(CaretUsesTheActualWrapWidthBeforeAnEmptyRow);
        Run(CaretKeepsItsSideOfAnEarlyWrap);
        Run(RetainedUnitsExcludeAppendedText);
        Run(EmptyWrapCaretsSurviveWidthRoundTrips);
        Run(DocumentEndpointsIncludeEmptyContinuations);
        Run(CopiedLineEndpointsSurviveReflow);
        Run(LineEndpointFollowsARepopulatedContinuation);
        Run(SelectedEmptyRowsSurviveReflow);
        Run(EmptyRowSelectionTracksEditsBeforeTheWrap);
        Run(FillingAnEmptyContinuationKeepsTheSelectionBeforeItsFirstSpace);
        Run(SelectedBreakFollowsAnExpandedTab);
        Run(SelectedBreakTracksEditsToThePrecedingLine);
        Run(SelectionTracksCellsAfterPrefixEdits);
        Run(ShorteningRowsInvalidatesStaleSelectionEndpoints);
        Run(SelectionSurvivesMarksInsideWideCells);
        Run(CaretStaysOnTheSecondCellOfWideGlyphs);
        Run(CaretInErasedEarlyWrapGap);
        Run(CaretFollowsMarksWhenAWrapDisappears);
        Run(CaretKeepsTheOutgoingSideOfAnEmptyWrap);
        Run(SelectionTracksFilledEarlyWrapMargins);
        Run(SelectionTracksEditedWideWraps);
        Run(SelectionFollowsShortenedWrap);
        Run(LaterResizesDoNotChangeQueuedSelections);
        Run(AlternateResizeKeepsOnlySurvivingCells);
        Run(AlternateClipKeepsOnlyMarksOnSurvivingBoundaries);
        Run(AlternateResizeCollapsesAtTheLastSurvivingRow);
        Run(DeletedLineCollapsesAtThePrecedingBreak);
        Run(DeletedContinuationDoesNotSelectItsReplacement);
        Run(DeletedTailCannotBeReselectedByNewInput);
        Run(SelectionCannotSpanAReplacedContinuation);
        Run(SelectionCannotSpanAReplacedHardLine);
        Run(SelectionCannotFollowRetypedTabsOrMarks);
        Run(TabInExistingGapRefreshesSelection);
        Run(SelectionCannotSpanARetypedCell);
        Run(SelectionCannotSpanADeletedFragmentAfterSplit);
        Run(ShiftedContinuationsKeepTheirOwnCells);
        Run(SelectionTracksEditsBetweenResizes);
        Run(SelectionTracksOneReflowOnReturnFromAlternate);
        Run(SelectionDistinguishesMarksInsideAndAfterWideGlyphs);
        Run(SelectionKeepsMarksOnTheIncomingRow);
        Run(SelectionAfterRetiringEditedWraps);
        Run(SelectionDistinguishesRetiredFormatMarks);
        Run(NewlyReceivedMarksCannotInheritARetiredSelection);
        Run(ReplacingWideGlyphUpdatesCaretAffinity);
        Run(SelectionSurvivesEditedPrefixRetirement);
        Run(SelectionKeepsMarksAtWrapBoundaries);
        Run(SelectionExcludesNewMarksAtEitherEdge);
        Run(CaretFollowsAnExpandedTab);
        Run(CaretBeyondTheMarginStaysAfterTheText);
        Run(DocumentExpansionIncludesEmptyWraps);
        Run(ReceivedBlankLinesReplaceDisplayOnlyRows);
        Run(SelectionEndsAtTheOriginalTextBoundary);
        Run(SelectionEndsBeforeEmptyWrapContinuations);
        Run(SelectionSurvivesSkippedReflowSnapshots);
        Run(SelectionOmitsErasedWrapPadding);
        Run(SelectionOmitsGapsBeforeErasedContinuations);
        Run(ReusingAnErasedWrapRestoresTheCopiedGap);
        Run(WideMarginEraseLeavesNoCopyText);
        Run(SelectionKeepsExpandedTabAcrossReflow);
        Run(SelectionKeepsSplitTabWhenItRejoins);
        Run(SelectionKeepsTabSuffixAfterPrefixRetires);
        Run(ReflowPaintDoesNotChangeCopiedInput);
        Run(TextProviderKeepsLogicalTextAndSurvivingRanges);
        Run(TextProviderMovesByPinnedUnicodeCharacters);
    }

    private static void CaretInErasedEarlyWrapGap()
    {
        CheckCaretAcrossReflow(4, "ABC界\x1b[1;2H\x1b[J\x1b[1;4H");
        CheckCaretAcrossReflow(3, "AB界界\x1b[1;2H\x1b[J\x1b[1;3H");
    }

    private static void TextProviderKeepsLogicalTextAndSurvivingRanges() =>
        WithTerminal(6, 3, TextProviderKeepsLogicalTextAndSurvivingRanges);

    private static void WithTerminal(int columns, int rows, Action<TerminalOutput> check)
    {
        var terminal = new TerminalOutput(columns, retainedRowLimit: 100, screenRows: rows);
        try { check(terminal); }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void RestoreErasedWrapCursor(TerminalOutput terminal, string color)
    {
        terminal.Receive(TerminalReceiveSource.Data,
            Encoding.UTF8.GetBytes($"AAAAAAA\x1b[2;1H{color}\x1b[J\x1b[3;2H\x1b[s\x1b[H"));
        foreach (int width in new[] { 8, 2, 7, 3 }) terminal.Resize(width, 6);
        terminal.Receive(TerminalReceiveSource.Data, "\x1b[u"u8);
    }

    private static (TerminalSurface Surface, ITextProvider Provider) CreateTextProvider(TerminalSnapshot snapshot)
    {
        var surface = new TerminalSurface();
        surface.SetSnapshot(snapshot);
        return (surface, (ITextProvider)UIElementAutomationPeer.CreatePeerForElement(surface));
    }

    private static (TerminalSurface Surface, ITextProvider Provider) LayoutTextProvider(TerminalOutput terminal)
    {
        var (surface, provider) = CreateTextProvider(terminal.GetRows());
        surface.Scroller.Measure(new Size(320, 240));
        surface.Scroller.Arrange(new Rect(0, 0, 320, 240));
        surface.Scroller.UpdateLayout();
        return (surface, provider);
    }

    private static (TerminalSurface Surface, ITextProvider Provider, ITextRangeProvider Held)
        LayoutWithCaret(TerminalOutput terminal)
    {
        var (surface, provider) = LayoutTextProvider(terminal);
        return (surface, provider, provider.GetSelection().Single());
    }

    private static void RetainedUnitsExcludeAppendedText()
    {
        foreach (string update in new[] { "Z", "\r\nZ", "\x1b[2;1HZ" })
        WithTerminal(4, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABCDE\x1b[1;2H\x1b[J"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var character = provider.DocumentRange.Clone();
            character.ExpandToEnclosingUnit(TextUnit.Character);
            var line = provider.DocumentRange.Clone();
            line.ExpandToEnclosingUnit(TextUnit.Line);
            var endpoint = character.Clone();
            endpoint.MoveEndpointByRange(TextPatternRangeEndpoint.End, character, TextPatternRangeEndpoint.Start);
            if (endpoint.MoveEndpointByUnit(TextPatternRangeEndpoint.End, TextUnit.Character, 1) != 1)
                throw new InvalidOperationException("Could not cover the first character.");
            var found = provider.DocumentRange.FindText("A", false, false)!;
            character.Select();
            var ranges = new[] { character, endpoint, line, found, provider.GetSelection().Single() };
            foreach (var range in ranges) Equal(range.GetText(-1), "A");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(update));
            surface.SetSnapshot(terminal.GetRows());
            foreach (var range in ranges) Equal(range.GetText(-1), "A");
            Equal(provider.GetSelection().Single().GetText(-1), "A");
        });
    }

    private static void EmptyWrapCaretsSurviveWidthRoundTrips()
    {
        foreach (int[] widths in new int[][] { [4, 3], [2, 3], [8, 2, 7, 3] })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "AAAAAAA\x1b[2;1H\x1b[J"u8);
            var (surface, provider, held) = LayoutWithCaret(terminal);
            var empty = provider.GetVisibleRanges().Skip(1).ToArray();
            foreach (int width in widths)
            {
                terminal.Resize(width, 6);
                if (intermediate || width == widths[^1]) surface.SetSnapshot(terminal.GetRows());
            }
            var current = provider.GetSelection().Single();
            var restored = provider.GetVisibleRanges().Skip(1).ToArray();
            if (!held.Compare(current) || empty.Length != 2 || restored.Length != empty.Length ||
                !empty[0].Compare(restored[0]) || !empty[1].Compare(restored[1]))
                throw new InvalidOperationException($"Lost the empty row across {string.Join(",", widths)}, intermediate={intermediate}.");
        });
    }

    private static void DocumentEndpointsIncludeEmptyContinuations()
    {
        const TextPatternRangeEndpoint start = TextPatternRangeEndpoint.Start, end = TextPatternRangeEndpoint.End;
        foreach (string input in new[] { "AAAAAAA\x1b[2;1H\x1b[J", "AAAAAAA\x1b[2J" })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider) = LayoutTextProvider(terminal);
            var document = provider.DocumentRange;
            foreach (var unit in new[] { TextUnit.Document, TextUnit.Format })
            {
                var range = document.Clone();
                range.MoveEndpointByRange(end, range, start);
                if (range.MoveEndpointByUnit(end, unit, 1) != 1 || !range.Compare(document) ||
                    range.MoveEndpointByUnit(end, TextUnit.Line, 1) != 0)
                    throw new InvalidOperationException($"{unit} skipped the last empty row.");
                range.MoveEndpointByRange(start, range, end);
                if (range.MoveEndpointByUnit(start, unit, -1) != -1 || !range.Compare(document) ||
                    range.MoveEndpointByUnit(start, unit, -1) != 0)
                    throw new InvalidOperationException($"{unit} skipped the first row.");
            }
        });
    }

    private static void CopiedLineEndpointsSurviveReflow()
    {
        const TextPatternRangeEndpoint end = TextPatternRangeEndpoint.End;
        foreach (string input in new[] { "ABCDEF", "AAAAAAA\x1b[2;1H\x1b[J", "AAAAAAA\x1b[2J" })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider) = LayoutTextProvider(terminal);
            var first = provider.DocumentRange;
            first.ExpandToEnclosingUnit(TextUnit.Line);
            terminal.Resize(8, 6);
            surface.SetSnapshot(terminal.GetRows());
            var copy = provider.DocumentRange;
            copy.MoveEndpointByRange(end, first, end);
            if (!copy.Compare(first)) throw new InvalidOperationException("Endpoint copy changed the range.");
            terminal.Resize(3, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (!copy.Compare(first) || copy.MoveEndpointByUnit(end, TextUnit.Line, 1) != 1 ||
                first.MoveEndpointByUnit(end, TextUnit.Line, 1) != 1 || !copy.Compare(first))
                throw new InvalidOperationException("Copied endpoint lost its side of the wrap.");
            if (input == "ABCDEF") Equal(copy.GetText(-1), input);
        });
    }

    private static void LineEndpointFollowsARepopulatedContinuation()
    {
        foreach (int width in new[] { 4, 6, 8 })
        foreach (bool notify in new[] { true, false })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "AAAAAAA\x1b[2;1H\x1b[J"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var held = provider.DocumentRange;
            held.ExpandToEnclosingUnit(TextUnit.Line);
            terminal.Receive(TerminalReceiveSource.Data, "X"u8);
            if (notify) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(3, 6);
            surface.SetSnapshot(terminal.GetRows());
            var current = provider.DocumentRange;
            current.ExpandToEnclosingUnit(TextUnit.Line);
            if (!held.Compare(current) || held.MoveEndpointByUnit(TextPatternRangeEndpoint.End, TextUnit.Line, 1) != 1)
                throw new InvalidOperationException($"Lost the boundary before X via {width}, notify={notify}.");
            Equal(held.GetText(-1), "AAAX");
        });
    }

    private static void EmptyRowSelectionTracksEditsBeforeTheWrap()
    {
        foreach (bool notify in new[] { false, true })
        foreach (int row in new[] { 1, 2 })
        foreach (int column in new[] { 3, 2, 1 })
        WithTerminal(3, 6, terminal =>
        {
            string input = new string('A', row * 3 + 1) + "\x1b[2;1H\x1b[J";
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider) = LayoutTextProvider(terminal);
            var held = provider.GetVisibleRanges()[row];
            held.Select();
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"\x1b[1;{column}H\x1b[K\x1b[2;1H"));
            if (notify) surface.SetSnapshot(terminal.GetRows());
            foreach (int width in new[] { 4, 3 })
            {
                terminal.Resize(width, 6);
                surface.SetSnapshot(terminal.GetRows());
            }
            var expected = provider.GetVisibleRanges()[row];
            foreach (var range in new[] { held, provider.GetSelection().Single() })
            {
                if (!range.Compare(expected) || range.Clone().Move(TextUnit.Line, -row) != -row)
                    throw new InvalidOperationException($"Lost empty row {row} after erasing from column {column}, notify={notify}.");
                range.ExpandToEnclosingUnit(TextUnit.Line);
                Equal(range.GetText(-1), "");
            }
        });
    }

    private static void FillingAnEmptyContinuationKeepsTheSelectionBeforeItsFirstSpace()
    {
        foreach (bool notify in new[] { true, false })
        foreach (string input in new[] { " Z", "  Z" })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABCD\x1b[1;2H\x1b[J"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var held = provider.GetVisibleRanges()[1];
            held.Select();
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[2;1H" + input));
            if (notify) surface.SetSnapshot(terminal.GetRows());
            ResizeRoundTrip(terminal, surface, 4, true, width =>
            {
                foreach (var range in new[] { held, provider.GetSelection().Single() })
                {
                    var prefix = provider.DocumentRange;
                    prefix.MoveEndpointByRange(TextPatternRangeEndpoint.End, range, TextPatternRangeEndpoint.Start);
                    Equal(prefix.GetText(-1), "A  ");
                    var next = range.Clone();
                    next.ExpandToEnclosingUnit(TextUnit.Character);
                    Equal(next.GetText(-1), " ");
                }
            });
        });
    }

    private static void ResizeRoundTrip(TerminalOutput terminal, TerminalSurface surface,
        int via, bool intermediate, Action<int>? check = null)
    {
        var original = surface.Snapshot!;
        foreach (int width in new[] { via, original.Columns })
        {
            terminal.Resize(width, original.ScreenRows);
            if (!intermediate && width == via) continue;
            surface.SetSnapshot(terminal.GetRows());
            check?.Invoke(width);
        }
    }

    private static void CaretFollowsAnExpandedTab()
    {
        foreach (int columns in new[] { 4, 8, 10 })
        foreach (string input in new[] { "A\t", "ABC\t", "A\t\t", "A　\t", "\t", "A\t\x1b[1D", "A\t\x1b[2D" })
            CheckCaretAcrossReflow(columns, input);
    }

    private static void CaretStaysOnTheSecondCellOfWideGlyphs()
    {
        foreach (string input in new[] { "界A\x1b[1;2H", "AB界D\x1b[1;4H", "AB界\ufeffD\x1b[1;4H",
            "ABC界DEF\x1b[1;5H", "界XYZ\x1b[1;2H\ufeff" })
            CheckCaretAcrossReflow(8, input);
    }

    private static void ReplacingWideGlyphUpdatesCaretAffinity()
    {
        foreach (var (before, after, column) in new[]
        {
            ("界A", "XY", 2), ("XYA", "界", 2),
            ("XYAB", "界\ufeff", 3), ("界\ufeffAB", "XY", 3)
        })
        foreach (bool intermediate in new[] { true, false })
        WithTerminal(8, 6, terminal =>
        {
            string move = $"\x1b[1;{column}H";
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(before + move));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[H" + after + move));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            ResizeRoundTrip(terminal, surface, 2, true, width =>
            {
                CheckCaret(held, provider, $"after writing {after} at width {width}");
            });
        });
    }

    private static void CaretKeepsTheOutgoingSideOfAnEmptyWrap()
    {
        foreach (var (width, input, final) in new[]
        {
            (2, "ABC界\x1b[1;2H\x1b[J\x1b[2;2H", 3),
            (4, "ABCDEFG界\x1b[2;1H\x1b[J\x1b[2;4H", 7)
        })
        WithTerminal(width, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            terminal.Resize(final, 6);
            surface.SetSnapshot(terminal.GetRows());
            CheckCaret(held, provider, $"after widening an empty wrap from {width} to {final}");
        });
    }

    private static void CaretFollowsMarksWhenAWrapDisappears()
    {
        foreach (string marks in new[] { "\ufeff", "\ufeff\ufeff" })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(
                "ABC界\x1b[2;1H" + marks + "\x1b[1;4H"));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            terminal.Resize(5, 6);
            surface.SetSnapshot(terminal.GetRows());
            CheckCaret(held, provider, "after joining a wrap with leading marks");
            held.ExpandToEnclosingUnit(TextUnit.Character);
            Equal(held.GetText(-1), "界");
        });
    }

    private static void CheckCaretAcrossReflow(int columns, string input)
    {
        foreach (bool intermediate in new[] { true, false })
        WithTerminal(columns, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            ResizeRoundTrip(terminal, surface, 2, intermediate, width =>
            {
                CheckCaret(held, provider, $"after {input} at {columns} -> {width}, intermediate={intermediate}");
            });
        });
    }

    private static void CheckCaret(ITextRangeProvider held, ITextProvider provider, string context)
    {
        var live = provider.GetSelection().Single();
        if (!held.Compare(live)) throw new InvalidOperationException($"Caret position changed {context}.");
        var heldLine = held.Clone();
        var liveLine = live.Clone();
        heldLine.ExpandToEnclosingUnit(TextUnit.Line);
        liveLine.ExpandToEnclosingUnit(TextUnit.Line);
        if (!heldLine.Compare(liveLine)) throw new InvalidOperationException($"Caret reads a different line {context}.");
    }

    private static void CaretBeyondTheMarginStaysAfterTheText()
    {
        foreach (var (input, width) in new[] { ("AAA\x1b[1;6H", 3), ("A\t\x1b[1C", 4) })
        WithTerminal(10, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            ResizeRoundTrip(terminal, surface, width, true, _ =>
            {
                var live = provider.GetSelection().Single();
                if (!held.Compare(live) ||
                    live.CompareEndpoints(TextPatternRangeEndpoint.Start, provider.DocumentRange, TextPatternRangeEndpoint.End) != 0)
                    throw new InvalidOperationException("A clamped cursor moved the caret into the last character.");
            });
        });
    }

    private static void SelectedBreakFollowsAnExpandedTab()
    {
        foreach (bool intermediate in new[] { true, false })
        foreach (string text in new[] { "\n", "\nX" })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "A\t\r\nX"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var selection = new SelectionCheck(surface, provider, text);
            ResizeRoundTrip(terminal, surface, 2, intermediate, _ => selection.CheckMatch(text));
        });
    }

    private static void ShorteningRowsInvalidatesStaleSelectionEndpoints()
    {
        foreach (string erase in new[] { "\x1b[1;3H\x1b[K", "\x1b[H\x1b[2K" })
        WithTerminal(8, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "界ABCDEF\r\nX"u8);
            var (surface, _) = LayoutTextProvider(terminal);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(erase));
            var shortened = terminal.GetRows();
            surface.SetSnapshot(shortened);
            // The drag started before the first row was shortened.
            var stale = new TerminalMatch(0, 6, 1, 1);
            surface.AutomationSelect(stale);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;1H語"u8);
            var updated = terminal.GetRows();
            surface.SetSnapshot(updated);
            if (surface.Selection != null) throw new InvalidOperationException("Stale drag survived an erase.");
            foreach (var match in new[] { stale, new TerminalMatch(0, 0, 0, 6), new TerminalMatch(0, -1, 1, 1),
                new TerminalMatch(0, 0, 1, -1), new TerminalMatch(1, 1, 1, 0) })
                if (updated.MapMatchFrom(shortened, match) != null)
                    throw new InvalidOperationException($"Invalid range survived an edit: {match}.");
        });
    }

    private static void SelectionSurvivesMarksInsideWideCells()
    {
        foreach (string marks in new[] { "\ufeff", "\ufeff\ufeff" })
        foreach (string query in new[] { "XYZ", "界", marks, "界" + marks, marks + "X" })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "界XYZ\x1b[1;2H" + marks, query);
            ResizeRoundTrip(terminal, surface, 2, true, _ => selection.CheckMatch(query));
        });
    }

    private static (TerminalSurface Surface, SelectionCheck Selection) SelectAndEditPrefix(
        TerminalOutput terminal, string edit, bool intermediate, string query, bool backward = false)
    {
        var (surface, provider) = LayoutTextProvider(terminal);
        var selection = new SelectionCheck(surface, provider, query, backward);
        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
        if (intermediate) surface.SetSnapshot(terminal.GetRows());
        return (surface, selection);
    }

    private static void AdvanceHistory(TerminalOutput terminal, int lines) =>
        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(string.Concat(Enumerable.Repeat("\u001bEX", lines))));

    private static void SelectionFollowsShortenedWrap()
    {
        foreach (string suffix in new[] { "ZZ", "Z" })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("AB界界" + suffix));
            var (surface, provider) = LayoutTextProvider(terminal);
            var selection = new SelectionCheck(surface, provider, "Z");
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;3HY界"u8);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            ResizeRoundTrip(terminal, surface, 8, true, _ =>
            {
                Equal(selection.Document, "ABY界" + suffix);
                selection.CheckMatch("Z");
            });
        });
    }

    private static void LaterResizesDoNotChangeQueuedSelections()
    {
        WithTerminal(8, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABCD"u8);
            var before = terminal.GetRows();
            var (surface, provider) = CreateTextProvider(before);
            var selection = new SelectionCheck(surface, provider, "B");
            terminal.Receive(TerminalReceiveSource.Data, "EF"u8);
            var queued = terminal.GetRows();
            var match = new TerminalMatch(0, 1, 0, 2);
            foreach (int width in new[] { 8, 4, 8 })
            {
                terminal.Resize(width, 6);
                if (queued.MapMatchFrom(before, match) != match)
                    throw new InvalidOperationException($"Queued selection changed at width {width}.");
            }
            surface.SetSnapshot(queued);
            selection.CheckMatch("B");
        });
    }

    private static void AlternateResizeKeepsOnlySurvivingCells()
    {
        foreach (int width in new[] { 5, 2, 3, 6 })
        foreach (string query in new[] { "XY", "D", "CD" })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hABCDXY", query);
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (width < 4 && query.Contains('D'))
                selection.CheckRetired(width == 3 && query == "D" ? "ABC" : "AB");
            else selection.CheckMatch(query);
        });
    }

    private static void AlternateClipKeepsOnlyMarksOnSurvivingBoundaries()
    {
        foreach (int limit in new[] { 3, 2, 4 })
        foreach (bool intermediate in new[] { false, true })
        foreach (string marks in new[] { "\uFEFF", "\uFEFF\uFEFF" })
        WithTerminal(6, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data,
                Encoding.UTF8.GetBytes("\x1b[?47hAB界X\x1b[1;4H" + marks));
            var (surface, provider) = LayoutTextProvider(terminal);
            var selection = new SelectionCheck(surface, provider, marks);
            terminal.Resize(limit, 6);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(6, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (limit >= 3) selection.CheckMatch(marks);
            else selection.CheckRetired("AB");
        });
    }

    private static void AlternateResizeCollapsesAtTheLastSurvivingRow()
    {
        foreach (bool intermediate in new[] { false, true })
        foreach (string query in new[] { "CC", "DD" })
        foreach (bool extendPrevious in new[] { false, true })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hAA\r\nBB\r\nCC\r\nDD", query);
            terminal.Resize(4, 2);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(4, 6);
            if (extendPrevious) terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;3HZZZ"u8);
            else terminal.Receive(TerminalReceiveSource.Data, "\x1b[3;1HXX\r\nYY"u8);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, extendPrevious ? "AA\nBBZZZ" : "AA\nBB\nXX\nYY");
            selection.CheckRetired("AA\nBB");
        });
    }

    private static void DeletedLineCollapsesAtThePrecedingBreak()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (int width in new[] { 4, 8 })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(page + "AA\r\nBB\r\nCC\r\nDD"));
            var (surface, provider) = LayoutTextProvider(terminal);
            var selection = new SelectionCheck(surface, provider, "CC");
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[3;1H\x1b[M"u8);
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired("AA\nBB");
        });
    }

    private static void DeletedContinuationDoesNotSelectItsReplacement()
    {
        foreach (int initial in new[] { 4, 12 })
        foreach (var (width, height) in new[] { (12, 6), (4, 5), (4, 7) })
        foreach (bool intermediate in new[] { false, true })
        foreach (var (query, survivor) in new[] { ("Z", false), ("Z1", false), ("Z", true), ("Z4", true) })
        WithTerminal(initial, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABCDZ123Z456"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var selection = new SelectionCheck(surface, provider, query, backward: survivor);
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;1H\x1b[M"u8);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(width, height);
            surface.SetSnapshot(terminal.GetRows());
            if (survivor) selection.CheckMatch(query);
            else selection.CheckRetired("ABCD");
        });
    }

    private static void SelectionCannotSpanAReplacedContinuation()
    {
        foreach (int initial in new[] { 4, 12 })
        foreach (string replacement in new[] { "EFGH", "wxyz" })
        foreach (bool intermediate in new[] { false, true })
        foreach (string query in new[] { "CD", "IJK", "CDEFGHIJ", "CDEFGHIJK" })
        WithTerminal(initial, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDEFGHIJKL", query);
            terminal.Resize(12, 6);
            terminal.Resize(4, 6);
            if (intermediate && initial == 12) surface.SetSnapshot(terminal.GetRows());
            terminal.Receive(TerminalReceiveSource.Data,
                Encoding.UTF8.GetBytes("\x1b[2;1H\x1b[M\x1b[2;1H\x1b[L\x1b[1;4HD" + replacement + "I"));
            if (intermediate && initial == 4) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(12, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (query is "CD" or "IJK") selection.CheckMatch(query);
            else selection.CheckRetired();
        });
    }

    private static void SelectionCannotSpanAReplacedHardLine()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (bool intermediate in new[] { false, true })
        foreach (string query in new[] { "A\nBB\nC", "AA\nBB\nCC", "AA", "CC" })
        foreach (bool replace in new[] { false, true })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + "AA\r\nBB\r\nCC", query);
            terminal.Resize(4, 6);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            if (replace) terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;1H\x1b[M\x1b[LBB"u8);
            terminal.Resize(8, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (replace && query.Contains('\n')) selection.CheckRetired();
            else selection.CheckMatch(query);
        });
    }

    private static void SelectionCannotFollowRetypedTabsOrMarks()
    {
        foreach (var (input, query, erase, restore) in new[]
        {
            ("A\tB", "A       B", "\x1b[2G\x1b[7P", "\x1b[7@\t"),
            ("A\tB", "   ", "\x1b[2G\x1b[K", "\tB"),
            ("AB\ufeffCD", "\ufeff", "\x1b[3G\x1b[X", "\ufeffC"),
            ("A\ufeff\x1b[4GZ", "A\ufeff  Z", "\x1b[2G\x1b[X", "\ufeff"),
        })
        foreach (bool intermediate in new[] { false, true })
        foreach (bool resize in new[] { false, true })
        WithTerminal(12, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, input, query);
            string document = selection.Document;
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(erase));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(restore));
            if (resize) terminal.Resize(20, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, document);
            selection.CheckRetired();
        });
    }

    private static void TabInExistingGapRefreshesSelection()
    {
        foreach (bool cached in new[] { false, true })
        WithTerminal(10, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "A\x1b[9GB"u8);
            var previous = cached ? terminal.GetRows() : null;
            var (surface, selection) = SelectInput(terminal, "\x1b[2G\t", "       ");
            terminal.Resize(12, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch("       ");
            GC.KeepAlive(previous);
        });
    }

    private static (TerminalSurface Surface, SelectionCheck Selection) SelectInput(
        TerminalOutput terminal, string input, string query, bool backward = false)
    {
        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
        var (surface, provider) = LayoutTextProvider(terminal);
        return (surface, new SelectionCheck(surface, provider, query, backward));
    }

    private static void SelectionCannotSpanARetypedCell()
    {
        foreach (int initial in new[] { 4, 12 })
        foreach (bool intermediate in new[] { false, true })
        foreach (string edit in new[] { "\x1b[XG", "\x1b[P\x1b[@G", "\x1b[Xx" })
        foreach (string query in new[] { "CDEFGHIJ", "G", "EF", "HIJ" })
        WithTerminal(initial, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDEFGHIJKL", query);
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[2;3H" + edit));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(initial, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (query.Contains('G')) selection.CheckRetired();
            else selection.CheckMatch(query);
        });
    }

    private static void SelectionCannotSpanADeletedFragmentAfterSplit()
    {
        foreach (int via in new[] { 5, 8 })
        foreach (string query in new[] { "CDEFGHIJ", "FG", "J", "CD" })
        WithTerminal(10, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDEFGHIJ", query);
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;1H\r\n"u8);
            terminal.Resize(via, 6);
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;1H\x1b[M\x1b[L\x1b[1;4HDEFGHI"u8);
            terminal.Resize(10, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (query.Contains('G')) selection.CheckRetired();
            else selection.CheckMatch(query);
        });
    }

    private static void DeletedTailCannotBeReselectedByNewInput()
    {
        foreach (bool intermediate in new[] { false, true })
        foreach (string replacement in new[] { "Z123", "XY" })
        foreach (string query in new[] { "Z1", "23" })
        WithTerminal(12, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDZ123", query);
            terminal.Resize(4, 6);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Receive(TerminalReceiveSource.Data,
                Encoding.UTF8.GetBytes("\x1b[2;1H\x1b[M\x1b[1;4HD" + replacement));
            terminal.Resize(12, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired("ABCD");
        });
    }

    private static void ShiftedContinuationsKeepTheirOwnCells()
    {
        foreach (string shift in new[] { "\x1b[2;1H\x1b[L", "\x1b[2;6r\x1b[T", "\x1b[2;6r\x1b[2;1H\x1bM" })
        foreach (int initial in new[] { 4, 8 })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(initial, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABCDZXY"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var selection = new SelectionCheck(surface, provider, "Z", backward: true);
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(shift + "\x1b[1;4HDZ"));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(12, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, "ABCDZ\nZXY\n\n\n");
            selection.CheckMatch("Z");
        });
    }

    private static void SelectionTracksEditsBetweenResizes()
    {
        foreach (var (columns, middle, input, edit, expected, query, backward) in new[]
        {
            (2, 4, "ABC\x1b[2;1H\ufeff", "\x1b[H界\x1b[1;2H\ufeff", "界\ufeff\ufeffC", "\ufeffC", false),
            (2, 4, "ABC\x1b[2;1H\ufeff", "\x1b[H界\x1b[1;2H\ufeff", "界\ufeff\ufeffC", "\ufeff", true),
            (8, 2, "界\ufeffB", "\x1b[1;2H\ufeff", "界\ufeff\ufeffB", "\ufeffB", false),
            (8, 2, "界\ufeffB", "\x1b[1;2H\ufeff", "界\ufeff\ufeffB", "\ufeff", true),
            (8, 4, "AB\r\nXY", "\x1b[1;3HCDX", "ABCDXY", "AB", false),
            (8, 4, "AB\r\nXY", "\x1b[1;3HCDAB", "ABCDAB", "AB", false),
            (8, 4, "AB\r\nXY", "\x1b[1;3HCDX", "ABCDXY", "Y", false),
            (8, 4, "AB\r\nXYZ123", "\x1b[1;3HCD12", "ABCD12Z123", "Z", false),
            (8, 4, "AB\r\nXYZ123", "\x1b[1;3HCD12", "ABCD12Z123", "23", true),
            (8, 4, "AB\r\nAB界界ZX", "\x1b[1;3HCDABY界", "ABCDABY界ZX", "Z", false),
            (8, 4, "AB\r\nAB界界ZZ", "\x1b[1;3HCDABY界", "ABCDABY界ZZ", "Z", false),
            (8, 4, "AB\r\nABC界DDZ", "\x1b[2;4HX\x1b[1;3HCD1", "ABCD1BCX界DDZ", "Z", false),
            (8, 4, "AB\r\nABC界DZZ", "\x1b[2;4HX\x1b[1;3HCD1", "ABCD1BCX界DZZ", "Z", true),
            (8, 4, "AB界界ZZ", "\x1b[1;3HY界", "ABY界ZZ", "Z", false),
            (8, 4, "ABCD\ufeffCD", "\x1b[1;4HD\ufeff", "ABCD\ufeff\ufeffCD", "\ufeffC", false),
            (8, 4, "AB界界Z", "\x1b[1;3HY界", "ABY界Z", "Z", false),
            (4, 4, "ABCDEFG", "\x1b[H\r\n", "ABCD\nEFG", "FG", false),
            (8, 4, "ABCDEFG", "\x1b[H\r\n", "ABCD\nEFG", "E", false),
            (8, 4, "ABCDEFG", "\x1b[2;1H\x1b[L12345", "ABCD\n12345FG\n\n\n", "FG", false),
            (8, 4, "ABCDEFG", "\x1b[H\r\n", "ABCD\nEFG", "ABCD", false),
            (8, 4, "ABCDXYZTUV", "\x1b[H\r\n", "ABCD\nXYZTUV", "UV", false),
            (8, 4, "ABCDAB界界ZX", "\x1b[H\r\n\x1b[2;3HY界", "ABCD\nABY界ZX", "Z", false),
            (8, 4, "ABCDEFGHZZ", "\x1b[H\r\n\x1b[2;1H\r\n", "ABCD\nEFGH\nZZ", "Z", true),
            (5, 4, "ABC界DDZ", "\x1b[1;4HX", "ABCX界DDZ", "Z", false),
            (5, 4, "ABC界DDZ", "\x1b[1;4HX", "ABCX界DDZ", "D", true)
        })
        foreach (int final in new[] { columns, middle, 10 })
        foreach (bool showResize in new[] { false, true })
        foreach (bool showEdit in new[] { false, true })
        WithTerminal(columns, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider) = LayoutTextProvider(terminal);
            var selection = new SelectionCheck(surface, provider, query, backward);
            terminal.Resize(middle, 6);
            if (showResize) surface.SetSnapshot(terminal.GetRows());
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            if (showEdit) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(final, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, expected);
            selection.CheckMatch(query, $"{input} at {middle}/{final}, updates {showResize}/{showEdit}");
        });
    }

    private static void SelectionTracksOneReflowOnReturnFromAlternate()
    {
        foreach (var (width, input, expected) in new[]
        {
            (12, "AB界界DDDZZ", "ABY界DDDZZ"),
            (8, "AB界界Z", "ABY界Z")
        })
        foreach (bool backward in new[] { true, false })
        foreach (bool showEdit in new[] { false, true })
        foreach (bool restoreWidth in new[] { false, true })
        WithTerminal(width, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider) = LayoutTextProvider(terminal);
            var selection = new SelectionCheck(surface, provider, "Z", backward);
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;3HY界"u8);
            if (showEdit) surface.SetSnapshot(terminal.GetRows());
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[?47h"u8);
            terminal.Resize(width == 12 ? 8 : 5, 6);
            terminal.Resize(restoreWidth ? 4 : width, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[?47l"u8);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, expected);
            selection.CheckMatch("Z");
            terminal.Resize(10, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch("Z");
        });
    }

    private static void SelectionDistinguishesMarksInsideAndAfterWideGlyphs()
    {
        foreach (bool erase in new[] { true, false })
        foreach (bool last in new[] { false, true })
        foreach (int width in new[] { 8, 2, 3 })
        WithTerminal(8, 6, terminal =>
        {
            string input = "界\ufeffB" + (erase ? "\x1b[1;2H\ufeff" : "");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider) = LayoutTextProvider(terminal);
            string query = !erase && !last ? "\ufeffB" : "\ufeff";
            var selection = new SelectionCheck(surface, provider, query, backward: last);
            terminal.Receive(TerminalReceiveSource.Data, erase ? "\x1b[1;2H\x1b[X"u8 : "\x1b[1;2H\ufeff"u8);
            if (width != 8) terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (erase && !last) selection.CheckRetired();
            else selection.CheckMatch(query);
        });
    }

    private static void SelectionKeepsMarksOnTheIncomingRow()
    {
        foreach (bool retire in new[] { false, true })
        foreach (bool intermediate in new[] { false, true })
        foreach (bool parked in new[] { false, true })
        foreach (string marks in new[] { "\ufeff", "\ufeff\ufeff" })
        WithTerminal(retire ? 4 : 2, 6, terminal =>
        {
            string input = retire ? "ABCDCDEF" : "ABCD";
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input + "\x1b[2;1H" + marks));
            var (surface, provider) = LayoutTextProvider(terminal);
            string query = marks + (retire ? "CD" : "C");
            var selection = new SelectionCheck(surface, provider, query);
            string edit = retire ? "\x1b[1;4HD\ufeff\x1b[2;1H" : "\x1b[1;2HB\ufeff";
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            if (retire) AdvanceHistory(terminal, 98);
            if (parked) terminal.Receive(TerminalReceiveSource.Data, "\x1b[?47h"u8);
            terminal.Resize(retire ? 2 : 4, 6);
            if (parked) terminal.Receive(TerminalReceiveSource.Data, "\x1b[?47l"u8);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch(query);
        });
    }

    private static void NewlyReceivedMarksCannotInheritARetiredSelection()
    {
        // Exercise both eviction before reflow and eviction by reflow itself.
        foreach (var (columns, input, lines, width) in new[]
        {
            (2, "AB\ufeffCD", 99, 3),
            (4, "ABCD\ufeffCDEF", 98, 2),
        })
        foreach (bool intermediate in new[] { false, true })
        foreach (string marks in new[] { "\ufeff", "\ufeff\ufeff" })
        WithTerminal(columns, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider) = LayoutTextProvider(terminal);
            var selection = new SelectionCheck(surface, provider, "\ufeff");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[2;1H" + marks));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            AdvanceHistory(terminal, lines);
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(surface.Snapshot![0], marks + "CD");
            selection.CheckRetired();
        });
    }

    private static void SelectionDistinguishesRetiredFormatMarks()
    {
        foreach (var (input, edit) in new[]
        {
            ("AB\ufeffCD", ""), ("AB\ufeff\ufeffCD", ""), ("界CD\x1b[1;2H\ufeff", ""),
            ("AB\ufeffCD", "e\u0301B"), ("AB\ufeffCD", "界"), ("e\u0301B\ufeffCD", "AB")
        })
        foreach (string marks in new[] { "\ufeff", "\ufeff\ufeff" })
        foreach (bool retired in new[] { false, true })
        WithTerminal(2, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input + "\x1b[2;1H" + marks));
            var (surface, provider) = LayoutTextProvider(terminal);
            string query = retired ? "\ufeff" : marks + "CD";
            var selection = new SelectionCheck(surface, provider, query);
            if (edit.Length != 0)
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[H" + edit + "\x1b[2;1H"));
            AdvanceHistory(terminal, 99);
            terminal.Resize(3, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (retired) selection.CheckRetired();
            else selection.CheckMatch(query);
        });
    }

    private static void SelectionAfterRetiringEditedWraps()
    {
        foreach (string edit in new[] { "\x1b[1;4HX", "\x1b[1;4HX\x1b[2;1HYZ", "\x1b[2;1HY界" })
        foreach (int lines in new[] { 97, 98, 99 })
        foreach (int width in new[] { 2, 8 })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABC界DDEF"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var selection = new SelectionCheck(surface, provider, "EF");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit + "\x1b[3;1H"));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            AdvanceHistory(terminal, lines);
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (lines == 99) Equal(surface.Snapshot![0], "EF");
            selection.CheckMatch("EF");
        });
    }

    private static void SelectionTracksEditedWideWraps()
    {
        foreach (var (input, edit, query, width) in new[]
        {
            ("ABC界DEF", "\x1b[1;4HX\x1b[2;1HYZ", "DEF", 9),
            ("ABC界DEF", "\x1b[1;4HX\x1b[2;1H\x1b[2X", "DEF", 9),
            ("ABC界DDDEF", "\x1b[2;1HY界", "E", 10),
            ("ABC界DDDEF", "\x1b[2;1HY界", "D", 10),
            ("ABC界DD", "\x1b[1;4HX\x1b[2;1HYZ", "D", 9),
            ("ABC界DD", "\x1b[2;1HYZ", "D", 9),
        })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, selection) = SelectAndEditPrefix(terminal, edit, intermediate, query, backward: true);
            ResizeRoundTrip(terminal, surface, width, true, _ => selection.CheckMatch(query));
        });
    }

    private static void SelectionTracksFilledEarlyWrapMargins()
    {
        foreach (string query in new[] { "D", "界", "界D", "DD" })
        foreach (bool intermediate in new[] { false, true })
        foreach (string prefix in new[] { "e\u0301BC", "ABC", "界B" })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(prefix + "界DD"));
            var (surface, selection) = SelectAndEditPrefix(terminal, "\x1b[1;1HABCX", intermediate, query, backward: true);
            ResizeRoundTrip(terminal, surface, 9, true, _ =>
            {
                Equal(selection.Document, "ABCX界DD");
                selection.CheckMatch(query);
            });
        });
    }

    private static void SelectionTracksCellsAfterPrefixEdits()
    {
        foreach (var (prefix, replacement) in new[]
        {
            ("ABC", "e\u0301"), ("ABC", "A\ufeff"), ("e\u0301BC", "A"), ("ABC", "界"),
            ("ABC", "\x1b[1;3HC\ufeff"),
        })
        foreach (int columns in new[] { 3, 6 })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(columns, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(prefix + "DEF"));
            var (surface, selection) = SelectAndEditPrefix(terminal, "\x1b[1;1H" + replacement, intermediate, "DEF");
            foreach (int width in new[] { 4, columns })
            {
                terminal.Resize(width, 6);
                surface.SetSnapshot(terminal.GetRows());
                selection.CheckMatch("DEF");
            }
        });
    }

    private static void SelectionSurvivesEditedPrefixRetirement()
    {
        foreach (string replacement in new[] { "e\u0301", "界", "A\ufeff" })
        foreach (int lines in new[] { 99, 98 })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(6, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABCDEF"u8);
            var (surface, selection) = SelectAndEditPrefix(terminal, "\x1b[1;1H" + replacement, intermediate, "DEF");
            AdvanceHistory(terminal, lines);
            terminal.Resize(3, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch("DEF");
        });
    }

    private static void SelectionKeepsMarksAtWrapBoundaries()
    {
        foreach (var (text, query) in new[]
        {
            ("ABC\ufeffDEF", "DEF"), ("AB\ufeff界EF", "界"), ("ABC\ufeffDEF", "\ufeff"),
            ("ABC\ufeff\ufeffDEF", "C\ufeff"), ("ABC\ufeff\ufeffDEF", "\ufeffD"),
        })
        WithTerminal(6, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, text, query);
            ResizeRoundTrip(terminal, surface, 3, true, _ => selection.CheckMatch(query));
        });
    }

    private static void SelectionExcludesNewMarksAtEitherEdge()
    {
        foreach (string query in new[] { "ABC", "DEF" })
        foreach (int width in new[] { 6, 3, 4 })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(6, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDEF", query);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;4H\ufeff"u8);
            if (intermediate)
            {
                surface.SetSnapshot(terminal.GetRows());
                selection.CheckMatch(query);
            }
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch(query);
        });
    }

    private static void SelectedBreakTracksEditsToThePrecedingLine()
    {
        foreach (bool notify in new[] { true, false })
        foreach (string text in new[] { "\n", "\nX" })
        foreach (string edit in new[] { "\x1b[1;4HZ", "\x1b[1;2H\x1b[K" })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABC\r\nX"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var selection = new SelectionCheck(surface, provider, text);
            void CheckBreak()
            {
                surface.SetSnapshot(terminal.GetRows());
                selection.CheckMatch(text);
            }
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            if (notify) CheckBreak();
            terminal.Resize(2, 6);
            CheckBreak();
        });
    }

    private static void SelectedEmptyRowsSurviveReflow()
    {
        foreach (int row in new[] { 1, 2 })
        foreach (bool intermediate in new[] { true, false })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "AAAAAAA\x1b[2;1H\x1b[J"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var held = provider.GetVisibleRanges()[row];
            held.Select();
            ResizeRoundTrip(terminal, surface, 8, intermediate);
            var selected = provider.GetSelection().Single();
            if (!selected.Compare(held) || !selected.Compare(provider.GetVisibleRanges()[row]))
                throw new InvalidOperationException($"Lost selected row {row}, intermediate={intermediate}.");
            selected.ExpandToEnclosingUnit(TextUnit.Line);
            Equal(selected.GetText(-1), "");
        });
    }

    private static void DocumentExpansionIncludesEmptyWraps()
    {
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "AAAAAAA\x1b[2J"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var doc = provider.DocumentRange;
            var all = doc.Clone();
            all.ExpandToEnclosingUnit(TextUnit.Document);
            Equal(all.GetText(-1), "");
            if (!all.Compare(doc)) throw new InvalidOperationException("Document expansion skipped empty rows.");
            all.ExpandToEnclosingUnit(TextUnit.Line);
            if (all.Move(TextUnit.Line, 1) != 1 || all.Move(TextUnit.Line, 1) != 1 || all.Move(TextUnit.Line, 1) != 0)
                throw new InvalidOperationException("Could not visit every empty line.");
        });
    }

    private static void SearchEndsInsideTheRequestedRow()
    {
        foreach (string input in new[] { "ABCDEF", "ABCDEFG\x1b[2;1H\x1b[J", "ABC\r\nDEF" })
        WithTerminal(3, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider) = LayoutTextProvider(terminal);
            var first = provider.GetVisibleRanges()[0];
            foreach (bool backward in new[] { false, true })
            {
                var match = first.FindText("ABC", backward, false)
                    ?? throw new InvalidOperationException("Missing first-row match.");
                Equal(match.GetText(-1), "ABC");
                const TextPatternRangeEndpoint end = TextPatternRangeEndpoint.End;
                if (match.CompareEndpoints(end, first, end) != 0)
                    throw new InvalidOperationException("Search escaped the first row.");
                match.Select();
                if (!provider.GetSelection().Single().Compare(match))
                    throw new InvalidOperationException("Selecting the match changed its endpoints.");
            }
        });
    }

    private static void CaretInErasedSuffixKeepsItsColumn()
    {
        foreach (int column in new[] { 4, 3, 2 })
        WithTerminal(4, 6, terminal =>
        {
            string input = $"AAAAA\x1b[1;{column}H\x1b[J" + (column == 4 ? "" : "\x1b[4G");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            terminal.Resize(3, 6);
            surface.SetSnapshot(terminal.GetRows());
            var live = provider.GetSelection().Single();
            if (!held.Compare(live) || held.Clone().Move(TextUnit.Line, -1) != -1)
                throw new InvalidOperationException($"Lost the caret after erasing from column {column}.");
            held.ExpandToEnclosingUnit(TextUnit.Line);
            Equal(held.GetText(-1), "");
        });
    }

    private static void WrapBoundariesRemainOrdered()
    {
        const TextPatternRangeEndpoint start = TextPatternRangeEndpoint.Start, end = TextPatternRangeEndpoint.End;
        foreach (int width in new[] { 2, 3, 4, 5, 6, 7, 8 })
        foreach (string erase in new[] { "\x1b[2;1H\x1b[J", "\x1b[2J\x1b[2;1H", "\x1b[2J\x1b[3;1H" })
        foreach (int column in new[] { 1, 2, 3 })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"AAAAAAA{erase}\x1b[{column}G"));
            var (surface, provider) = LayoutTextProvider(terminal);
            var visible = provider.GetVisibleRanges();
            var boundary = visible[0].Clone();
            boundary.MoveEndpointByRange(start, visible[0], end);
            boundary.MoveEndpointByRange(end, visible[1], start);
            var held = provider.GetSelection().Single();
            if (boundary.CompareEndpoints(start, boundary, end) >= 0)
                throw new InvalidOperationException("The two sides of the initial wrap must be distinct.");
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (boundary.CompareEndpoints(start, boundary, end) > 0)
                throw new InvalidOperationException($"Inverted wrap at width {width}.");
            Equal(boundary.GetText(-1), "");
            CheckCaret(held, provider, $"at width {width}, column {column}, {erase}");
        });
    }

    private static void LineEndpointsSurviveWidthRoundTrips()
    {
        foreach (int width in new[] { 2, 4, 6, 8 })
        foreach (bool intermediate in new[] { true, false })
        foreach (string input in new[] { "ABCDEF", "AAAAAAA\x1b[2J", "AAAAAAA\x1b[2;1H\x1b[J" })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider) = LayoutTextProvider(terminal);
            var line = provider.DocumentRange;
            line.ExpandToEnclosingUnit(TextUnit.Line);
            ResizeRoundTrip(terminal, surface, width, intermediate);
            var current = provider.DocumentRange;
            current.ExpandToEnclosingUnit(TextUnit.Line);
            if (!line.Compare(current) || line.MoveEndpointByUnit(TextPatternRangeEndpoint.End, TextUnit.Line, 1) != 1)
                throw new InvalidOperationException($"Lost the line boundary via {width}, intermediate={intermediate}, {input}.");
            Equal(line.GetText(-1), input == "ABCDEF" ? input : current.GetText(-1));
        });
    }

    private static void UnsuccessfulMovesPreserveTheRange()
    {
        static void Check(ITextRangeProvider range, TextUnit unit, int count)
        {
            var before = range.Clone();
            if (range.Move(unit, count) != 0 || !range.Compare(before))
                throw new InvalidOperationException($"Unexpected move by {count} {unit} from '{before.GetText(-1)}'.");
        }
        WithTerminal(3, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABCDEF"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var document = provider.DocumentRange;
            var e = document.FindText("E", false, false)!;
            Check(e, TextUnit.Line, 0);
            Check(e, TextUnit.Line, 1);
            Check(document, TextUnit.Character, 0);
            Check(document, TextUnit.Character, -1);
            Check(document.FindText("F", false, false)!, TextUnit.Character, 1);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2J"u8);
            surface.SetSnapshot(terminal.GetRows());
            var last = provider.GetVisibleRanges()[^1];
            Check(last, TextUnit.Line, 0);
            Check(last, TextUnit.Line, 1);
            Check(last, TextUnit.Character, 1);
        });
    }

    private static void RepeatedSnapshotsKeepLineEndpoints()
    {
        foreach (string input in new[] { "ABCDEF", "AAABBBCCC" })
        WithTerminal(3, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var view = terminal.GetRows();
            var (surface, provider) = CreateTextProvider(view);
            foreach (var snapshot in new[] { view, terminal.GetRows() })
            {
                var line = provider.DocumentRange;
                line.ExpandToEnclosingUnit(TextUnit.Line);
                surface.SetSnapshot(snapshot);
                if (line.MoveEndpointByUnit(TextPatternRangeEndpoint.End, TextUnit.Line, 1) != 1)
                    throw new InvalidOperationException("Could not extend the first line.");
                Equal(line.GetText(-1), input[..6]);
            }
        });
    }

    private static void CaretKeepsItsSideOfAnEarlyWrap()
    {
        foreach (var (input, expected) in new[]
        {
            ("AA界\x1b[1;3H", "AA"),
            ("AA界界\x1b[1;3H\x1b[J", "AA"),
            ("AA界\x1b[2;1H", "界"),
            ("AA界界\x1b[2;1H\x1b[J", ""),
        })
        foreach (int via in new[] { 2, 4 })
        foreach (bool intermediate in new[] { true, false })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            ITextRangeProvider? narrow = null;
            ResizeRoundTrip(terminal, surface, via, intermediate, width =>
            {
                var current = provider.GetSelection().Single();
                if (width == 2) narrow = current;
                if (!held.Compare(current) || narrow != null && !narrow.Compare(current))
                    throw new InvalidOperationException($"Caret mismatch at width {width} for {input}.");
            });
            var live = provider.GetSelection().Single();
            foreach (var range in new[] { held, live })
            {
                range.ExpandToEnclosingUnit(TextUnit.Line);
                Equal(range.GetText(-1), expected);
            }
            if (!held.Compare(live)) throw new InvalidOperationException($"Caret changed sides via {via} for {input}.");
        });
    }

    private static void CaretUsesTheActualWrapWidthBeforeAnEmptyRow()
    {
        foreach (var (input, expected) in new[]
        {
            ("AA界界\x1b[2;1H", "AA"),
            ("AAAAAAA\x1b[1;3H", ""),
            ("AAAAAAA\x1b[2;1H", ""),
        })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input + "\x1b[J\x1b[2;2H"));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            terminal.Resize(4, 6);
            surface.SetSnapshot(terminal.GetRows());
            var live = provider.GetSelection().Single();
            foreach (var range in new[] { live, held })
            {
                var line = range.Clone();
                line.ExpandToEnclosingUnit(TextUnit.Line);
                Equal(line.GetText(-1), expected);
            }
            if (!held.Compare(live)) throw new InvalidOperationException($"Caret moved after {input}.");
        });
    }

    private static void HeightChangesKeepTheCaretOnItsEmptyRow()
    {
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "AAAAAAA\x1b[2;1H\x1b[J"u8);
            var (surface, provider) = CreateTextProvider(terminal.GetRows());
            var held = provider.GetSelection().Single();
            foreach (int height in new[] { 7, 5, 6 })
            {
                terminal.Resize(3, height);
                surface.SetSnapshot(terminal.GetRows());
                if (!held.Compare(provider.GetSelection().Single()))
                    throw new InvalidOperationException("Height change moved the retained caret to a different continuation.");
            }
        });
    }

    private static void CaretStaysCollapsedAcrossReflow()
    {
        foreach (var (width, input, column, resized, previousLine) in new[]
        {
            (8, "ABCDEFG", 7, 3, "DEF"),
            (8, "ABCDEFG", 4, 3, "ABC"),
            (8, "ABCDEFG", 6, 3, "ABC"),
            (4, "ABCD", 3, 2, "AB"),
        })
        {
            WithTerminal(width, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"{input}\x1b[1;{column}H"));
                var (surface, provider) = CreateTextProvider(terminal.GetRows());
                var caret = provider.GetSelection().Single();
                terminal.Resize(resized, 3);
                for (int snapshot = 0; snapshot < 2; snapshot++)
                {
                    surface.SetSnapshot(terminal.GetRows());
                    if (caret.CompareEndpoints(TextPatternRangeEndpoint.Start, caret, TextPatternRangeEndpoint.End) != 0)
                        throw new InvalidOperationException($"Reflow at column {column} separated the caret endpoints.");
                    var moved = caret.Clone();
                    if (moved.Move(TextUnit.Line, -1) != -1)
                        throw new InvalidOperationException("The retained caret did not move to the previous row.");
                    Equal(moved.GetText(-1), "");
                    moved.ExpandToEnclosingUnit(TextUnit.Line);
                    Equal(moved.GetText(-1), previousLine);
                }
            });
        }
    }

    private static void PageEndpointsFollowRetainedRows()
    {
        WithTerminal(8, 20, terminal =>
        {
            var lines = Enumerable.Range(1, 100).Select(row => $"R{row:D3}");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(string.Join("\r\n", lines)));
            var (surface, provider) = LayoutTextProvider(terminal);
            var frame = surface.Scroller;
            double rowHeight = surface.ExtentHeight / 100;
            var size = new Size(320, rowHeight * 20.5);
            frame.Measure(size);
            frame.Arrange(new Rect(size));
            frame.UpdateLayout();
            surface.ScrollToEnd();
            frame.UpdateLayout();
            if (surface.VisibleRows() != (80, 100))
                throw new InvalidOperationException($"Expected rows 81–100 in view, got {surface.VisibleRows()}.");

            var held = provider.DocumentRange.FindText("R045", false, false)!;
            foreach (string first in new[] { "R041", "R021" })
            {
                if (held.MoveEndpointByUnit(TextPatternRangeEndpoint.Start, TextUnit.Page, -1) != -1)
                    throw new InvalidOperationException("Could not move back one page boundary in scrollback.");
                Equal(held.GetText(4), first);
            }
            const TextPatternRangeEndpoint start = TextPatternRangeEndpoint.Start, end = TextPatternRangeEndpoint.End;
            if (held.MoveEndpointByUnit(start, TextUnit.Page, -2) != -1 ||
                held.MoveEndpointByUnit(start, TextUnit.Page, -1) != 0 ||
                held.MoveEndpointByUnit(end, TextUnit.Page, int.MaxValue) != 3 ||
                held.MoveEndpointByUnit(end, TextUnit.Page, 1) != 0 || !held.Compare(provider.DocumentRange))
                throw new InvalidOperationException("Page movement did not stop at the document boundaries.");
        });
    }

    private static void PagesUseWholeRowsAcrossSoftWraps()
    {
        WithTerminal(2, 2, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "AABBCCDDE"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var frame = surface.Scroller;
            var size = new Size(320, surface.ExtentHeight / 5 * 2.5);
            frame.Measure(size);
            frame.Arrange(new Rect(size));
            frame.UpdateLayout();
            frame.ScrollToTop();
            frame.UpdateLayout();

            var range = provider.DocumentRange.FindText("DD", false, false)!;
            range.ExpandToEnclosingUnit(TextUnit.Page);
            Equal(range.GetText(-1), "CCDD");
            surface.ScrollToEnd();
            frame.UpdateLayout();
            range.ExpandToEnclosingUnit(TextUnit.Page);
            Equal(range.GetText(-1), "CCDD");
            if (range.Move(TextUnit.Page, 2) != 1 || range.Move(TextUnit.Page, 1) != 0)
                throw new InvalidOperationException("Could not reach the partial last page.");
            Equal(range.GetText(-1), "E");
            if (range.Move(TextUnit.Page, int.MinValue) != -2)
                throw new InvalidOperationException("Could not return to the first page.");
            Equal(range.GetText(-1), "AABB");

            const TextPatternRangeEndpoint start = TextPatternRangeEndpoint.Start, end = TextPatternRangeEndpoint.End;
            var caret = provider.DocumentRange.FindText("DD", false, false)!;
            caret.MoveEndpointByRange(end, caret, start);
            if (caret.Move(TextUnit.Page, -1) != -1 ||
                caret.CompareEndpoints(start, range, end) != 0 || caret.CompareEndpoints(start, caret, end) != 0)
                throw new InvalidOperationException("The insertion point did not move to the preceding page boundary.");
        });
    }

    private static void TextProviderNavigatesEmptyWrapContinuations()
    {
        foreach (string color in EraseBackgrounds)
        {
            WithTerminal(3, 6, terminal =>
            {
                RestoreErasedWrapCursor(terminal, color);
                var (surface, provider) = LayoutTextProvider(terminal);
                Equal(provider.DocumentRange.GetText(-1), "AAA");
                var visible = provider.GetVisibleRanges();
                if (visible.Length != 3) throw new InvalidOperationException("Expected three retained rows.");
                foreach (var range in visible.Skip(1).Append(provider.GetSelection().Single()))
                {
                    var line = range.Clone();
                    line.ExpandToEnclosingUnit(TextUnit.Line);
                    Equal(line.GetText(-1), "");
                }
                var current = provider.DocumentRange;
                current.ExpandToEnclosingUnit(TextUnit.Line);
                Equal(current.GetText(-1), "AAA");
                for (int i = 1; i < visible.Length; i++)
                {
                    if (current.Move(TextUnit.Line, 1) != 1 ||
                        current.CompareEndpoints(TextPatternRangeEndpoint.Start, visible[i], TextPatternRangeEndpoint.Start) != 0)
                        throw new InvalidOperationException($"Could not reach continuation row {i + 1}.");
                    Equal(current.GetText(-1), "");
                }
                if (current.Move(TextUnit.Line, 1) != 0 || current.Move(TextUnit.Line, -3) != -2)
                    throw new InvalidOperationException("Line movement did not stop at the document edges.");
                Equal(current.GetText(-1), "AAA");
                var caret = provider.GetSelection().Single();
                if (caret.MoveEndpointByUnit(TextPatternRangeEndpoint.Start, TextUnit.Line, -1) != -1 ||
                    caret.CompareEndpoints(TextPatternRangeEndpoint.Start, visible[1], TextPatternRangeEndpoint.Start) != 0)
                    throw new InvalidOperationException("The caret skipped an empty wrapped row.");
            });

            WithTerminal(3, 6, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data,
                    Encoding.UTF8.GetBytes($"AAAAAAA\x1b[2;1H{color}\x1b[J\x1b[3;2H\x1b[s\x1b[H\x1b[u\r\nX"));
                var (surface, provider) = CreateTextProvider(terminal.GetRows());
                var line = provider.DocumentRange;
                Equal(line.GetText(-1), "AAA\nX");
                foreach (string expected in new[] { "AAA", "", "\n", "X" })
                {
                    line.ExpandToEnclosingUnit(TextUnit.Line);
                    Equal(line.GetText(-1), expected);
                    if (line.Move(TextUnit.Line, 1) != (expected == "X" ? 0 : 1))
                        throw new InvalidOperationException("Unexpected line boundary after a soft wrap.");
                }
            });
        }
    }

    private static void CopyAndAutomationExcludePaintOnlyRows()
    {
        foreach (string color in EraseBackgrounds)
        {
            WithTerminal(3, 6, terminal =>
            {
                RestoreErasedWrapCursor(terminal, color);
                TerminalSnapshot view = terminal.GetRows();
                if (view.Count != (color.Length == 0 ? 3 : 6) || view.ScreenStartRow != 0 ||
                    view.CursorRow != 2 || view.CursorColumn != 1)
                    throw new InvalidOperationException("Page paint changed the restored cursor or snapshot extent.");
                var surface = new TerminalSurface();
                CheckDocument(surface, view, "AAA", "AAA");
                surface.AutomationSelect(new TerminalMatch(0, 0, view.Count - 1, 0));
                var selected = new SelectionCheck(surface);
                terminal.Receive(TerminalReceiveSource.Data, "Z"u8);
                surface.SetSnapshot(terminal.GetRows());
                selected.Check("AAA", "AAA");
            });
        }

        foreach (string edit in new[] { "J", "K", "X", "@", "P" })
        {
            WithTerminal(8, 3, terminal =>
            {
                var surface = new TerminalSurface();
                terminal.Receive(TerminalReceiveSource.Data,
                    Encoding.UTF8.GetBytes($"A\x1b[44m\x1b[J\x1b[3;1H\x1b[{edit}"));
                CheckDocument(surface, terminal.GetRows(), "A", "A");
                terminal.Resize(8, 2);
                var resized = terminal.GetRows();
                if (resized.ScreenStartRow != 0)
                    throw new InvalidOperationException($"Editing an unused row with CSI {edit} added scrollback.");
                CheckDocument(surface, resized, "A", "A");
            });
        }
    }

    private static void ReceivedBlankLinesReplaceDisplayOnlyRows()
    {
        WithTerminal(8, 3, terminal =>
        {
            var surface = new TerminalSurface();
            terminal.Receive(TerminalReceiveSource.Data, "A\x1b[44m\x1b[J\x1b[m"u8);
            terminal.Resize(9, 3);
            TerminalSnapshot painted = terminal.GetRows();
            int blue = 0;
            for (int row = 0; row < painted.Count; row++)
                foreach (TerminalCell cell in painted.GetCells(row).Span)
                    if (cell.IsErased && cell.Style.Background == 0x0000ee) blue++;
            if (blue != 23) throw new InvalidOperationException($"Expected 23 blue cells, got {blue}.");
            CheckDocument(surface, painted, "A", "A");
            surface.AutomationSelect(new TerminalMatch(1, 0, 2, 0));
            CheckCopy(surface, null);
            var provider = (ITextProvider)UIElementAutomationPeer.CreatePeerForElement(surface);
            Equal(provider.GetSelection().Single().GetText(-1), "");

            terminal.Receive(TerminalReceiveSource.Data, "\r\n"u8);
            CheckDocument(surface, terminal.GetRows(), "A\n", "A\r\n");
            terminal.Receive(TerminalReceiveSource.Data, "\r\n  "u8);
            CheckDocument(surface, terminal.GetRows(), "A\n\n  ", "A\r\n\r\n  ");
            CheckDocument(surface, painted, "A", "A");
        });
    }

    private static void SelectionEndsAtTheOriginalTextBoundary()
    {
        foreach (bool blankLine in new[] { false, true })
        foreach (string update in new[] { "", "\r\n", "\r\nTEST" })
        {
            WithTerminal(8, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, "A\x1b[44m\x1b[J\x1b[m"u8);
                if (blankLine) terminal.Receive(TerminalReceiveSource.Data, "\r\n"u8);
                var surface = new TerminalSurface();
                var before = terminal.GetRows();
                surface.SetSnapshot(before);
                var selection = new TerminalMatch(0, 0, 2, 0);
                surface.AutomationSelect(selection);
                var selected = new SelectionCheck(surface);
                string expected = blankLine ? "A\n" : "A";
                string copied = blankLine ? "A\r\n" : "A";
                selected.Check(expected, copied);
                if (update.Length == 0) terminal.Resize(9, 3);
                else terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(update));
                var after = terminal.GetRows();
                surface.SetSnapshot(after);
                selected.Check(expected, copied);
                var expectedRange = blankLine ? new TerminalMatch(0, 0, 1, 0) : new TerminalMatch(0, 0, 0, 1);
                if (after.MapMatchFrom(before, selection) != expectedRange)
                    throw new InvalidOperationException("Remapped the selection past its original text boundary.");
            });
        }
    }

    private static void SelectionEndsBeforeEmptyWrapContinuations()
    {
        foreach (string color in EraseBackgrounds)
        foreach (string update in new[] { "Z", "\r\nZ" })
        foreach (bool selectDocument in new[] { false, true })
        {
            WithTerminal(4, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"ABCDE\x1b[1;2H{color}\x1b[J\x1b[m"));
                var surface = new TerminalSurface();
                var before = terminal.GetRows();
                surface.SetSnapshot(before);
                if (selectDocument)
                    ((ITextProvider)UIElementAutomationPeer.CreatePeerForElement(surface)).DocumentRange.Select();
                else
                    surface.AutomationSelect(new TerminalMatch(0, 0, before.Count - 1, 0));
                var selected = new SelectionCheck(surface);
                selected.Check("A", "A");
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(update));
                surface.SetSnapshot(terminal.GetRows());
                Equal(selected.Document, update == "Z" ? "AZ" : "A\nZ");
                selected.Check("A", "A");
                terminal.Receive(TerminalReceiveSource.Data, "\x1b[HX"u8);
                surface.SetSnapshot(terminal.GetRows());
                CheckCopy(surface, null);
            });
        }
    }

    private static void SelectionSurvivesSkippedReflowSnapshots()
    {
        foreach (bool showIntermediate in new[] { false, true })
        {
            WithTerminal(4, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, "ABCDE\x1b[44m\x1b[J\x1b[m"u8);
                var surface = new TerminalSurface();
                surface.SetSnapshot(terminal.GetRows());
                surface.AutomationSelect(new TerminalMatch(0, 0, 2, 0));
                var selected = new SelectionCheck(surface);
                selected.Check("ABCDE", "ABCDE");
                terminal.Resize(2, 3);
                if (showIntermediate) surface.SetSnapshot(terminal.GetRows());
                terminal.Resize(4, 3);
                surface.SetSnapshot(terminal.GetRows());
                selected.CheckEntireDocument("ABCDE");
                terminal.Resize(2, 3);
                terminal.Receive(TerminalReceiveSource.Data, "\x1b[HX"u8);
                terminal.Resize(4, 3);
                surface.SetSnapshot(terminal.GetRows());
                CheckCopy(surface, null);
            });
        }
    }

    private sealed class SelectionCheck
    {
        private readonly TerminalSurface surface;
        private readonly ITextProvider provider;
        private readonly ITextRangeProvider original;

        public SelectionCheck(TerminalSurface surface)
        {
            this.surface = surface;
            provider = (ITextProvider)UIElementAutomationPeer.CreatePeerForElement(surface);
            original = provider.GetSelection().Single();
        }

        public string Document => provider.DocumentRange.GetText(-1);

        private readonly bool backward;

        public SelectionCheck(TerminalSurface surface, ITextProvider provider, string query, bool backward = false)
        {
            this.surface = surface;
            this.provider = provider;
            this.backward = backward;
            original = Find(query);
            original.Select();
        }

        private ITextRangeProvider Find(string query) => provider.DocumentRange.FindText(query, backward, false)
            ?? throw new InvalidOperationException($"Missing text [{query}].");

        public void CheckMatch(string query, string? context = null)
        {
            var expected = Find(query);
            foreach (var range in new[] { original, provider.GetSelection().Single() })
            {
                Equal(range.GetText(-1), query);
                if (!range.Compare(expected)) throw new InvalidOperationException($"Selection moved for [{query}]. {context}");
            }
            CheckCopy(surface, query.Replace("\n", "\r\n"));
        }

        public void CheckRetired(string? survivingPrefix = null)
        {
            if (surface.Selection != null) throw new InvalidOperationException("A retired range was reselected.");
            Equal(original.GetText(-1), "");
            if (survivingPrefix != null)
            {
                const TextPatternRangeEndpoint end = TextPatternRangeEndpoint.End;
                var prefix = Find(survivingPrefix);
                if (original.CompareEndpoints(TextPatternRangeEndpoint.Start, prefix, end) != 0 ||
                    original.CompareEndpoints(end, prefix, end) != 0)
                    throw new InvalidOperationException($"Clipped range did not collapse after [{survivingPrefix}].");
            }
            CheckCopy(surface, null);
        }

        public void CheckEntireDocument(string expected)
        {
            Equal(Document, expected);
            Check(expected, expected);
        }

        public void Check(string expectedText, string expectedCopy)
        {
            Equal(original.GetText(-1), expectedText);
            Equal(provider.GetSelection().Single().GetText(-1), expectedText);
            CheckCopy(surface, expectedCopy);
        }
    }

    private static void CheckCopy(TerminalSurface surface, string? expected)
    {
        string? copied = null;
        surface.CopyTarget = value => copied = value;
        surface.Copy();
        if (expected is null)
        {
            if (copied is not null) throw new InvalidOperationException("Copied a display-only row.");
            return;
        }
        Equal(copied ?? throw new InvalidOperationException("Copy did not produce text."), expected);
    }

    private static readonly string[] EraseBackgrounds = ["", "\x1b[44m"];

    private static void SelectionOmitsErasedWrapPadding()
    {
        foreach (string color in EraseBackgrounds)
        foreach (var (input, expected) in new[]
        {
            ("ABCDE\x1b[1;2H", "A"),
            ("A  DE\x1b[1;4H", "A  "),
            ("界 BC\x1b[1;4H", "界 "),
        })
        {
            CheckReflowSelection(input, color, expected, [5]);
            CheckReflowSelection(input, color, expected, [2, 4]);
            CheckReflowSelection(input, color, expected, [2, 4], showIntermediate: false);
        }
    }

    private static void SelectionOmitsGapsBeforeErasedContinuations()
    {
        foreach (string color in EraseBackgrounds)
        foreach (string erase in new[] { "J", "K", "2X" })
        foreach (var (prefix, expected) in new[]
        {
            ("A\x1b[J\x1b[4G", "A"),
            ("A\x1b[4G", "A"),
            ("A\x1b[3G\t", "A  "),
            ("A  ", "A  "),
            ("A\t", "A  "),
            ("ABC", "ABC"),
        })
        {
            string input = prefix + "界\x1b[2;1H";
            CheckReflowSelection(input, color, expected, [5, 4], erase: erase);
            CheckReflowSelection(input, color, expected, [2, 4], erase: erase);
        }
    }

    private static void ReusingAnErasedWrapRestoresTheCopiedGap()
    {
        foreach (int width in new[] { 4, 8, 80 })
        foreach (string erase in new[] { "J", "K", "2X", "2P" })
        foreach (string color in EraseBackgrounds)
        foreach (bool displayErase in new[] { true, false })
            Check($"A\x1b[{width}G", "A", width, erase, color, displayErase);

        Check("A  ", "A  ", 4, "J", "", true);
        Check("A\t", "A  ", 4, "J", "", true);

        static void Check(string prefix, string erased, int width, string erase, string color, bool displayErase)
        {
            WithTerminal(width, 3, terminal =>
            {
                var surface = new TerminalSurface();
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(
                    $"{prefix}界\x1b[2;1H{color}\x1b[{erase}"));
                if (displayErase) CheckDocument(surface, terminal.GetRows(), erased, erased);

                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"\x1b[1;{width}H界"));
                string expected = "A" + new string(' ', width - 2) + "界";
                CheckDocument(surface, terminal.GetRows(), expected, expected);
                var selected = new SelectionCheck(surface);
                terminal.Resize(width + 1, 3);
                surface.SetSnapshot(terminal.GetRows());
                selected.CheckEntireDocument(expected);
            });
        }
    }

    private static void WideMarginEraseLeavesNoCopyText()
    {
        foreach (string color in EraseBackgrounds)
        foreach (int column in new[] { 3, 4 })
        {
            WithTerminal(4, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(
                    $"AB界Z\x1b[2;1H\x1b[J\x1b[1;{column}H{color}\x1b[1J\x1b[m"));
                var surface = new TerminalSurface();
                CheckDocument(surface, terminal.GetRows(), "", null);
                foreach (int width in new[] { 2, 5 })
                {
                    terminal.Resize(width, 3);
                    CheckDocument(surface, terminal.GetRows(), "", null);
                }
            });
        }
    }

    private static void SelectionKeepsExpandedTabAcrossReflow()
    {
        foreach (string color in EraseBackgrounds)
        {
            CheckReflowSelection("A\t界\x1b[2;1H", color, "A  ", [5]);
            CheckReflowSelection("A\t界\x1b[2;1H", color, "A  ", [2, 5]);
            CheckReflowSelection("A\t界\x1b[2;1H", color, "A  ", [2, 4]);
            CheckReflowSelection("界\t界\x1b[2;1H", color, "界 ", [2, 4]);
            CheckReflowSelection("A\t界\x1b[3;1H", color, "A  界", [2, 4]);
            foreach (int[] widths in new int[][] { [11], [8, 11], [2, 11] })
                CheckReflowSelection("A\tABC\x1b[1;9H", color, "A       ", widths, columns: 10);
        }
    }

    private static void CheckReflowSelection(string input, string color, string expected, int[] widths,
        bool showIntermediate = true, int columns = 4, string erase = "J")
    {
        WithTerminal(columns, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input + color + "\x1b[" + erase + "\x1b[m"));
            var surface = new TerminalSurface();
            SelectAllRows(surface, terminal.GetRows());
            var selected = new SelectionCheck(surface);
            selected.CheckEntireDocument(expected);
            for (int i = 0; i < widths.Length; i++)
            {
                terminal.Resize(widths[i], 3);
                if (!showIntermediate && i + 1 < widths.Length) continue;
                surface.SetSnapshot(terminal.GetRows());
                selected.CheckEntireDocument(expected);
            }
        });
    }

    private static void SelectionKeepsSplitTabWhenItRejoins()
    {
        foreach (string erase in new[] { "", "\x1b[J", "\x1b[44m\x1b[J\x1b[m" })
        foreach (var (width, narrow, text, expected) in new[]
        {
            (4, 2, "A\t", "A  "),
            (8, 4, "A\t", "A      "),
            (10, 7, "A\t\t", "A       "),
            (10, 8, "A\t\t", "A       "),
            (16, 8, "A\t\t", "A       "),
        })
        {
            WithTerminal(width, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(text + erase));
                var surface = new TerminalSurface();
                CheckDocument(surface, terminal.GetRows(), "A", "A");
                terminal.Resize(narrow, 3);
                CheckDocument(surface, terminal.GetRows(), expected, expected);
                var selected = new SelectionCheck(surface);
                terminal.Resize(width, 3);
                surface.SetSnapshot(terminal.GetRows());
                selected.CheckEntireDocument(expected);
            });
        }
    }

    private static void SelectionKeepsTabSuffixAfterPrefixRetires()
    {
        foreach (string color in EraseBackgrounds)
        foreach (int lines in new[] { 97, 98 })
        {
            WithTerminal(8, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"A\t界\x1b[2;1H{color}\x1b[J\x1b[m"));
                AdvanceHistory(terminal, lines);
                var surface = new TerminalSurface();
                var before = terminal.GetRows();
                surface.SetSnapshot(before);
                var suffix = new TerminalMatch(0, 4, 0, 7);
                surface.AutomationSelect(suffix);
                var selected = new SelectionCheck(surface);
                selected.Check("   ", "   ");
                terminal.Resize(3, 3);
                var after = terminal.GetRows();
                surface.SetSnapshot(after);
                selected.Check("   ", "   ");
                int first = lines == 98 ? 0 : 1;
                if (after.MapMatchFrom(before, suffix) != new TerminalMatch(first, 1, first + 1, 1))
                    throw new InvalidOperationException("The selected tab suffix moved within the retained text.");
                if (lines == 98 && after.MapMatchFrom(before, new TerminalMatch(0, 1, 0, 3)) is not null)
                    throw new InvalidOperationException("Retired tab spaces matched a different part of the tab.");
            });
        }
    }

    private static void ReflowPaintDoesNotChangeCopiedInput()
    {
        foreach (string input in new[] { "ABCDE", "ABCDEFGH", "ABCDEFGHI", "ABCDEFGHIJKL" })
        {
            WithTerminal(4, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data,
                    Encoding.UTF8.GetBytes($"{input}\x1b[2;2H\x1b[44m\x1b[J\x1b[m"));
                terminal.Resize(8, 3);
                CheckDocument(new TerminalSurface(), terminal.GetRows(), "ABCDE", "ABCDE");
            });
        }

        foreach (string color in EraseBackgrounds)
        foreach (var (edit, width, restore, expected) in new[]
        {
            ("\x1b[J", 7, "", "ABCDEFQ"),
            ("\x1b[J\u001b7\x1b[H", 7, "\u001b8", "ABCDEFQ"),
            ("", 8, "", "ABCDEFG  Q"),
        })
        {
            WithTerminal(8, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data,
                    Encoding.UTF8.GetBytes($"ABCDEFGH{color}\x1b[@\x1b[m界\x1b[2K"));
                terminal.Resize(3, 3);
                if (edit.Length != 0) terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
                terminal.Resize(width, 3);
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(restore + "Q"));
                CheckDocument(new TerminalSurface(), terminal.GetRows(), expected, expected);
            });
        }
    }

    private static void SelectAllRows(TerminalSurface surface, TerminalSnapshot view)
    {
        surface.SetSnapshot(view);
        surface.AutomationSelect(new TerminalMatch(0, 0, view.Count - 1, view[^1].Length));
    }

    private static void CheckDocument(TerminalSurface surface, TerminalSnapshot view, string expectedText, string? expectedCopy)
    {
        SelectAllRows(surface, view);
        CheckCopy(surface, expectedCopy);
        var provider = (ITextProvider)UIElementAutomationPeer.CreatePeerForElement(surface);
        Equal(provider.DocumentRange.GetText(-1), expectedText);
        Equal(provider.GetSelection().Single().GetText(-1), expectedText);
        provider.DocumentRange.Select();
        CheckCopy(surface, expectedCopy);
    }

    private static void TextProviderKeepsLogicalTextAndSurvivingRanges(TerminalOutput terminal)
    {
        var surface = new TerminalSurface();
        terminal.Receive(TerminalReceiveSource.Data, "ABCDEFGHIJKL\r\nZ"u8);
        surface.SetSnapshot(terminal.GetRows());
        var peer = (TerminalAutomationPeer)UIElementAutomationPeer.CreatePeerForElement(surface);
        ITextProvider provider = peer;
        ITextRangeProvider all = provider.DocumentRange;
        Equal(all.GetText(-1), "ABCDEFGHIJKL\nZ");
        Equal(all.GetText(5), "ABCDE");
        ITextRangeProvider match = all.FindText("GHI", backward: false, ignoreCase: false)!;
        Equal(match.GetText(-1), "GHI");
        terminal.Resize(3, 3);
        var resized = terminal.GetRows();
        surface.SetSnapshot(resized);
        Equal(match.GetText(-1), "GHI");
        all = provider.DocumentRange;
        Equal(all.FindText("cDeF", backward: true, ignoreCase: true)!.GetText(-1), "CDEF");
        Equal(all.FindText("L\nZ", backward: false, ignoreCase: false)!.GetText(-1), "L\nZ");
        var displayed = all.Clone();
        displayed.ExpandToEnclosingUnit(TextUnit.Line);
        Equal(displayed.GetText(-1), "ABC");
        if (displayed.Move(TextUnit.Line, 1) != 1)
            throw new InvalidOperationException("UI Automation could not move across a soft-wrap boundary.");
        Equal(displayed.GetText(-1), "DEF");
        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(string.Concat(Enumerable.Repeat("\r\nnext", 150))));
        var retired = terminal.GetRows();
        surface.SetSnapshot(retired);
        Equal(match.GetText(-1), "");
        if (!provider.DocumentRange.GetText(-1).EndsWith("next", StringComparison.Ordinal))
            throw new InvalidOperationException("The UIA provider did not expose the complete retained range.");

        string line = "needle" + new string('x', 1018);
        var largeRows = Enumerable.Range(0, 33_000).Select(index =>
            new TerminalSnapshot.Row(index, index, 0, line, false, default, null, null, 0)).ToArray();
        surface.SetSnapshot(new TerminalSnapshot(largeRows, false, 0, 0, 1024, 1, 0,
            false, TerminalCursorShape.Block, false, default));
        all = provider.DocumentRange;
        Equal(all.FindText("Needle", backward: true, ignoreCase: true)!.GetText(-1), "needle");
        all.ExpandToEnclosingUnit(TextUnit.Character);
        if (all.Move(TextUnit.Character, 1) != 1)
            throw new InvalidOperationException("A large UIA document blocked character navigation.");
        Equal(all.GetText(-1), "e");
        try
        {
            _ = provider.DocumentRange.GetText(-1);
            throw new InvalidOperationException("The full UIA document exceeded its budget without failing.");
        }
        catch (InvalidOperationException error) when (error.Message.Contains("snapshot budget", StringComparison.Ordinal)) { }
    }

    private static void TextProviderMovesByPinnedUnicodeCharacters()
    {
        var terminal = new TerminalOutput();
        terminal.Receive(TerminalReceiveSource.Data, "A👩‍💻B"u8);
        var (surface, provider) = CreateTextProvider(terminal.GetRows());
        ITextRangeProvider range = provider.DocumentRange;
        range.ExpandToEnclosingUnit(TextUnit.Character);
        Equal(range.GetText(-1), "A");
        if (range.Move(TextUnit.Character, 1) != 1)
            throw new InvalidOperationException("The UIA range did not advance a character.");
        Equal(range.GetText(-1), "👩‍💻");
        range.MoveEndpointByUnit(TextPatternRangeEndpoint.End, TextUnit.Character, -1);
        Equal(range.GetText(-1), "");

        var saturated = new TerminalOutput(columns: 6, retainedRowLimit: 100, screenRows: 3);
        try
        {
            string retained = "👩" + new string('\u0301', 254) + "\u200D";
            byte[] bytes = Encoding.UTF8.GetBytes(retained + "💻😀");
            for (int index = 0; index < bytes.Length; index += 7)
                saturated.Receive(TerminalReceiveSource.Data, bytes.AsSpan(index, Math.Min(7, bytes.Length - index)));
            surface.SetSnapshot(saturated.GetRows());
            range = provider.DocumentRange;
            range.ExpandToEnclosingUnit(TextUnit.Character);
            Equal(range.GetText(-1), retained);
            var anchor = range.Clone();
            if (range.Move(TextUnit.Character, 1) != 1)
                throw new InvalidOperationException("The UIA range split or joined the bounded stored span.");
            Equal(range.GetText(-1), "😀");
            saturated.Resize(4, 3);
            surface.SetSnapshot(saturated.GetRows());
            Equal(anchor.GetText(-1), retained);
            saturated.Receive(TerminalReceiveSource.Data, "\u001b[?1049halternate"u8);
            surface.SetSnapshot(saturated.GetRows());
            Equal(provider.DocumentRange.GetText(-1), "alternate");
            saturated.Receive(TerminalReceiveSource.Data, "\u001b[?1049l"u8);
            surface.SetSnapshot(saturated.GetRows());
            Equal(provider.DocumentRange.GetText(-1), retained + "😀");
            byte[] tail = Encoding.UTF8.GetBytes(string.Concat(Enumerable.Repeat("\r\ntail", 120)));
            saturated.Receive(TerminalReceiveSource.Data, tail);
            surface.SetSnapshot(saturated.GetRows());
            Equal(anchor.GetText(-1), "");
        }
        finally
        {
            terminal.ReleaseNativeState();
            saturated.ReleaseNativeState();
        }
    }

    private static void TerminalSurfaceRendersItsCellSnapshot()
    {
        TerminalBackgroundAndViewportUseWholeCells();
        TerminalTabStartsAtItsHeader();
        TerminalInputPrecedesStatusInKeyboardNavigation();
        SwitchingTerminalTabsRestoresInputFocus();
        TerminalCompositionIgnoresRemoteCursorVisibility();
        TerminalStatusBarKeepsItsHeight();
        TerminalSearchFloatsOverThePanes();
        TerminalTailFollowDrawsTheLatestRowsFirst();
        foreach (var (background, expected) in new (uint, uint)[]
        {
            (0xFFFFFF, 0), (0xFFD54F, 0), (0x0050A0, 0xFFFFFF), (0xFF0000, 0),
        })
            if (TerminalSurface.ContrastCursor(background) != expected)
                throw new InvalidOperationException("The cursor chose the lower-contrast fill.");
        var output = new TerminalOutput(columns: 80);
        output.Receive(TerminalReceiveSource.Data,
            "TabTty terminal\r\n\u001b[31mRed\u001b[0m White\r\n日本語 あいうえお 👩‍💻\r\n"u8);
        var surface = new TerminalSurface();
        surface.SetSnapshot(output.GetRows());
        surface.SetSearch(new TerminalMatch(1, 4, 1, 9), [], scroll: false);
        var frame = surface.Scroller;
        frame.Measure(new Size(900, 230));
        frame.Arrange(new Rect(0, 0, 900, 230));
        frame.UpdateLayout();
        SetTerminalTestDpi(frame, surface, 1);
        var bitmap = new RenderTargetBitmap(900, 230, 96, 96, PixelFormats.Pbgra32);
        bitmap.Render(frame);
        byte[] pixels = new byte[900 * 230 * 4];
        bitmap.CopyPixels(pixels, 900 * 4, 0);
        if (!Enumerable.Range(0, pixels.Length / 4).Any(index =>
                pixels[index * 4 + 2] > 100 && pixels[index * 4] < 80))
            throw new InvalidOperationException($"The terminal renderer did not draw its red rendition. " +
                $"Presentation={surface.IsCurrentSnapshotRendered}, viewport={surface.ViewportHeight}, " +
                $"pixels={pixels.Count(value => value != 0)}.");
        string? artifact = Environment.GetEnvironmentVariable("TABTTY_RENDER_ARTIFACT");
        if (artifact is not null)
        {
            var encoder = new PngBitmapEncoder();
            encoder.Frames.Add(BitmapFrame.Create(bitmap));
            using var file = new FileStream(artifact, FileMode.Create, FileAccess.Write);
            encoder.Save(file);
        }
    }

    private static void TerminalTailFollowDrawsTheLatestRowsFirst()
    {
        var output = new TerminalOutput(columns: 80, screenRows: 24);
        var surface = new TerminalSurface();
        var frame = surface.Scroller;
        var size = new Size(900, 230);
        surface.SetSnapshot(output.GetRows());
        frame.Measure(size);
        frame.Arrange(new Rect(size));
        frame.UpdateLayout();

        for (int row = 0; row < 100; row++)
            output.Receive(TerminalReceiveSource.Data, "one more line\r\n"u8);
        var snapshot = output.GetRows();
        bool rendered = false;
        surface.ViewportRendered += () =>
        {
            if (!ReferenceEquals(surface.Snapshot, snapshot)) return;
            if (surface.VisibleRows().End != snapshot.Count)
                throw new InvalidOperationException("The live-following viewport drew the old history range.");
            rendered = true;
        };
        surface.UpdateSnapshotPosition(snapshot);
        frame.UpdateLayout();
        if (!rendered) throw new InvalidOperationException("The live-following viewport never drew the new output.");
        output.ReleaseNativeState();
    }

    private static void SetTerminalTestDpi(FrameworkElement root, TerminalSurface surface, double scale)
    {
        static bool Matches(Visual visual, double scale)
        {
            var dpi = VisualTreeHelper.GetDpi(visual);
            return dpi.DpiScaleX == scale && dpi.DpiScaleY == scale;
        }
        if (!Matches(root, scale) || !Matches(surface, scale))
        {
            VisualTreeHelper.SetRootDpi(root, new DpiScale(scale, scale));
            surface.InvalidateMeasure();
            surface.InvalidateVisual();
            root.UpdateLayout();
        }
        if (!Matches(root, scale) || !Matches(surface, scale))
            throw new InvalidOperationException($"The test root and terminal must both render at {scale}.");
    }

    private static void TerminalBackgroundAndViewportUseWholeCells()
    {
        var glyph = new FormattedText("M", System.Globalization.CultureInfo.InvariantCulture,
            FlowDirection.LeftToRight, new Typeface("Consolas"), 11d * 96 / 72, Brushes.White, 1);
        double rowHeight = Math.Ceiling(glyph.Height);
        double cellWidth = glyph.WidthIncludingTrailingWhitespace;
        foreach (bool alternate in new[] { false, true })
        {
            var output = new TerminalOutput(columns: 80, screenRows: 32);
            string band = new(' ', 72);
            string text = (alternate ? "\u001b[?1049h" : "") +
                string.Join("\r\n", Enumerable.Range(0, 32).Select(row =>
                    (row % 2 == 0 ? "\u001b[7m" : "\u001b[48;2;255;255;255m") + band +
                    "\u001b[0;48;2;0;128;255m    \u001b[0m"));
            output.Receive(TerminalReceiveSource.Data, System.Text.Encoding.ASCII.GetBytes(text));
            var snapshot = output.GetRows();
            var surface = new TerminalSurface();
            surface.SetSnapshot(snapshot);
            var frame = surface.Scroller;
            frame.VerticalScrollBarVisibility = ScrollBarVisibility.Hidden;
            frame.HorizontalScrollBarVisibility = ScrollBarVisibility.Hidden;
            foreach (double heightInRows in new[] { 23.99, 24, 24.4 })
            {
                var size = new Size(8 + cellWidth * 76.4, rowHeight * heightInRows);
                frame.Measure(size);
                frame.Arrange(new Rect(size));
                frame.UpdateLayout();
                SetTerminalTestDpi(frame, surface, 1);
                surface.ScrollToEnd();
                frame.UpdateLayout();
                int visible = (int)Math.Floor(heightInRows);
                if (surface.VisibleRows() != (snapshot.Count - visible, snapshot.Count))
                    throw new InvalidOperationException($"The bottom viewport clips a row at {heightInRows} row heights. " +
                        $"Actual {surface.VisibleRows()}, viewport {frame.ViewportHeight}, offset {surface.VerticalOffset}.");
                var clip = ((RectangleGeometry)surface.Clip).Rect;
                if (Math.Abs(clip.Width - 76 * cellWidth) > 0.01 || Math.Abs(clip.Height - visible * rowHeight) > 0.01)
                    throw new InvalidOperationException("The viewport did not fit complete cells.");
                double top = surface.TranslatePoint(clip.TopLeft, frame).Y;
                if (Math.Abs(top) > 0.01)
                    throw new InvalidOperationException("The latest output moved away from the top of the terminal.");
            }
            foreach (double scale in new[] { 1.0, 1.25 })
            {
                SetTerminalTestDpi(frame, surface, scale);
                double firstRowTop = surface.TranslatePoint(((RectangleGeometry)surface.Clip).Rect.TopLeft, frame).Y;
                var bitmap = new RenderTargetBitmap((int)Math.Ceiling(frame.ActualWidth * scale),
                    (int)Math.Ceiling(frame.ActualHeight * scale), 96 * scale, 96 * scale, PixelFormats.Pbgra32);
                bitmap.Render(frame);
                int start = (int)Math.Ceiling(4 * scale) + 1;
                int end = (int)Math.Floor((4 + 72 * cellWidth) * scale) - 1;
                int sampleY = (int)((firstRowTop + rowHeight / 2) * scale);
                var pixels = new byte[(end - start) * 4];
                bitmap.CopyPixels(new Int32Rect(start, sampleY, end - start, 1), pixels, pixels.Length, 0);
                if (pixels.Any(channel => channel < 250))
                    throw new InvalidOperationException($"A continuous background has an interior seam at scale {scale}.");
                bitmap.CopyPixels(new Int32Rect(end + (int)(cellWidth * scale), sampleY, 1, 1), pixels, 4, 0);
                if (pixels[0] < 250 || pixels[2] > 5)
                    throw new InvalidOperationException("The next background color did not start at its cell.");
            }
            SetTerminalTestDpi(frame, surface, 1);
            frame.ScrollToTop();
            frame.UpdateLayout();
            var historyClip = ((RectangleGeometry)surface.Clip).Rect;
            double historyTop = surface.TranslatePoint(historyClip.TopLeft, frame).Y;
            if (surface.VisibleRows() != (0, 25) || Math.Abs(historyTop) > 0.01 ||
                Math.Abs(historyClip.Height - frame.ViewportHeight) > 0.01)
                throw new InvalidOperationException("The history viewport did not show the next row in its fractional space.");
            var historyBitmap = new RenderTargetBitmap((int)Math.Ceiling(frame.ActualWidth),
                (int)Math.Ceiling(frame.ActualHeight), 96, 96, PixelFormats.Pbgra32);
            historyBitmap.Render(frame);
            var historyPixel = new byte[4];
            historyBitmap.CopyPixels(new Int32Rect(8, (int)(24 * rowHeight + 2), 1, 1), historyPixel, 4, 0);
            if (historyPixel.Any(channel => channel < 250))
                throw new InvalidOperationException("The next history row was not drawn into the fractional space.");
            output.ReleaseNativeState();
        }
    }

    private static void TerminalTabStartsAtItsHeader()
    {
        var window = new MainWindow((App)Application.Current) { ShowActivated = false, ShowInTaskbar = false };
        var tab = new TerminalTab("layout-fixture.ttty");
        var group = (TabControl)window.FindName("tabs");
        try
        {
            window.AddTerminalTab(tab);
            window.Show();
            window.UpdateLayout();
            var item = (TabItem)group.SelectedItem;
            var surface = FindControls<TerminalSurface>(tab).Single();
            double headerBottom = item.TranslatePoint(new Point(0, item.ActualHeight), group).Y;
            double gridTop = surface.TranslatePoint(((RectangleGeometry)surface.Clip).Rect.TopLeft, group).Y;
            if (Math.Abs(gridTop - headerBottom) > 1)
                throw new InvalidOperationException($"The terminal rows start {gridTop - headerBottom:F2} DIP below the tab.");
        }
        finally
        {
            group.Items.Clear();
            window.Close();
        }
    }

    private static void TerminalInputPrecedesStatusInKeyboardNavigation()
    {
        var tab = new TerminalTab("focus-fixture.ttty");
        var surface = FindControls<TerminalSurface>(tab).Single();
        var host = new Window { Content = tab, Width = 500, Height = 330, ShowInTaskbar = false };
        try
        {
            host.Show();
            host.Activate();
            host.UpdateLayout();
            tab.MoveFocus(new TraversalRequest(FocusNavigationDirection.First));
            var input = (TextBox)VisualTreeHelper.GetChild(surface, 0);
            if (!input.IsKeyboardFocused)
                throw new InvalidOperationException($"Entering the terminal tab focused {Keyboard.FocusedElement?.GetType().Name} instead of terminal input.");

            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
            var challenge = new SshChallenge(SshDestination.Parse("fixture.example", 22), "", "", [new("Code", false)]);
            var (dialog, _) = TerminalTab.CreateSshChallengeForm(host, challenge);
            dialog.ContentRendered += (_, _) => dialog.DialogResult = true;
            bool accepted = TabDecision.ShowFormAsync((App)Application.Current, dialog, deadline.Token).GetAwaiter().GetResult();
            host.Dispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
            if (accepted != true || !input.IsKeyboardFocused)
                throw new InvalidOperationException("Closing the authentication prompt did not return keyboard focus to terminal input.");

            var status = TerminalStatusBar(tab)
                .Children.OfType<TextBlock>().Single(label => label.Visibility == Visibility.Visible);
            if (!tab.MoveFocus(new TraversalRequest(FocusNavigationDirection.Last)) || !status.IsKeyboardFocused)
                throw new InvalidOperationException("The status details were not reachable by keyboard focus.");
        }
        finally { host.Close(); }
    }

    private static DockPanel TerminalStatusBar(TerminalTab tab) => FindControls<DockPanel>(tab).Single(panel =>
        panel.Children.OfType<TextBlock>().Any(label => label.Text == tab.ConnectionStatus));

    private static void SwitchingTerminalTabsRestoresInputFocus()
    {
        var host = new MainWindow((App)Application.Current) { ShowInTaskbar = false };
        var group = (TabControl)host.FindName("tabs");
        var first = new TerminalTab("first-focus-fixture.ttty");
        var second = new TerminalTab("second-focus-fixture.ttty");
        try
        {
            host.AddTerminalTab(first);
            host.AddTerminalTab(second);
            host.OpenForm("Settings", _ => { });
            host.Show();
            host.Activate();
            host.UpdateLayout();
            ((TabItem)group.SelectedItem).Focus();
            SelectAndCheck(0, first);
            SelectAndCheck(1, second);
            group.SelectedIndex = 0;
            SelectAndCheck(1, second);
        }
        finally
        {
            group.Items.Clear();
            host.Close();
        }

        void SelectAndCheck(int index, TerminalTab tab)
        {
            group.SelectedIndex = index;
            host.Dispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
            var surface = FindControls<TerminalSurface>(tab).Single();
            if (!((TextBox)VisualTreeHelper.GetChild(surface, 0)).IsKeyboardFocused)
                throw new InvalidOperationException($"Selecting a terminal tab focused {Keyboard.FocusedElement?.GetType().Name} instead of terminal input.");
        }
    }

    private static void TerminalCompositionIgnoresRemoteCursorVisibility()
    {
        var output = new TerminalOutput(columns: 80, screenRows: 4);
        try
        {
            output.Receive(TerminalReceiveSource.Data, "\u001b[?25l"u8);
            var surface = new TerminalSurface();
            surface.SetSnapshot(output.GetRows());
            surface.SetConnected(true);
            var frame = surface.Scroller;
            frame.VerticalScrollBarVisibility = ScrollBarVisibility.Hidden;
            frame.HorizontalScrollBarVisibility = ScrollBarVisibility.Hidden;
            var size = new Size(360, 120);
            frame.Measure(size);
            frame.Arrange(new Rect(size));
            frame.UpdateLayout();
            SetTerminalTestDpi(frame, surface, 1);
            var input = (TextBox)VisualTreeHelper.GetChild(surface, 0);
            byte[] before = Capture();
            var composition = new ImeTestComposition(input);
            input.RaiseEvent(new TextCompositionEventArgs(Keyboard.PrimaryDevice, composition)
                { RoutedEvent = TextCompositionManager.PreviewTextInputStartEvent });
            string preedit = string.Concat(Enumerable.Repeat("にほんご", 64));
            input.Text = preedit;
            frame.Dispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
            Equal(input.Text, preedit);
            composition.Update(preedit);
            input.RaiseEvent(new TextCompositionEventArgs(Keyboard.PrimaryDevice, composition)
                { RoutedEvent = TextCompositionManager.PreviewTextInputUpdateEvent });
            if (Capture().SequenceEqual(before))
                throw new InvalidOperationException($"The uncommitted composition was hidden with the remote cursor. " +
                    $"Active composition {surface.HasComposition}, cursor row {output.GetRows().CursorRow}, visible rows {surface.VisibleRows()}.");

            input.RaiseEvent(new TextCompositionEventArgs(Keyboard.PrimaryDevice, composition)
                { RoutedEvent = TextCompositionManager.PreviewTextInputEvent });
            if (!Capture().SequenceEqual(before))
                throw new InvalidOperationException("The composition remained on screen after completion.");
            frame.Dispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
            Equal(input.Text, "");

            byte[] Capture()
            {
                frame.Dispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
                frame.UpdateLayout();
                var bitmap = new RenderTargetBitmap((int)size.Width, (int)size.Height, 96, 96, PixelFormats.Pbgra32);
                bitmap.Render(frame);
                int stride = bitmap.PixelWidth * 4;
                var pixels = new byte[stride * bitmap.PixelHeight];
                bitmap.CopyPixels(pixels, stride, 0);
                return pixels;
            }
        }
        finally { output.ReleaseNativeState(); }
    }

    private sealed class ImeTestComposition(IInputElement source)
        : TextComposition(InputManager.Current, source, "", TextCompositionAutoComplete.Off)
    {
        public void Update(string preedit) => CompositionText = preedit;
    }

    private static void TerminalStatusBarKeepsItsHeight()
    {
        const double statusBarHeight = 30;
        var tab = new TerminalTab("layout-fixture.ttty");
        var surface = FindControls<TerminalSurface>(tab).Single();
        var footer = TerminalStatusBar(tab);
        if (footer.LastChildFill || footer.Children.OfType<TextBlock>().Any(label => DockPanel.GetDock(label) != Dock.Left))
            throw new InvalidOperationException("A tab-owned status was not grouped on the left.");
        var output = new TerminalOutput(columns: 80, screenRows: 32);
        for (int row = 0; row < 48; row++)
            output.Receive(TerminalReceiveSource.Data, "terminal output\r\n"u8);
        surface.SetSnapshot(output.GetRows());
        surface.Scroller.VerticalScrollBarVisibility = ScrollBarVisibility.Hidden;
        if (Math.Abs(surface.AutomationFontPoints - 11) > 0.01)
            throw new InvalidOperationException("The default terminal font was not 11 points.");
        double rowHeight = RowHeight(11);
        foreach (var scrollbar in new[] { ScrollBarVisibility.Hidden, ScrollBarVisibility.Visible })
        {
            surface.Scroller.HorizontalScrollBarVisibility = scrollbar;
            foreach (double heightInRows in new[] { 23.99, 24, 24.4 })
                CheckLayout(new Size(640, statusBarHeight + rowHeight * heightInRows), rowHeight);
        }
        tab.Zoom(4);
        CheckLayout(new Size(640, statusBarHeight + rowHeight * 24.4), RowHeight(15));
        const string pasteDetails = "Destination A — 1/20\nDestination B — 6/20";
        tab.SetBroadcastPasteProgress(pasteDetails);
        CheckLayout(new Size(260, statusBarHeight + rowHeight * 24.4), RowHeight(15));
        var progress = footer.Children.OfType<TextBlock>().Single(label => Equals(label.ToolTip, pasteDetails));
        var connection = footer.Children.OfType<TextBlock>().Single(label => label.Text == tab.ConnectionStatus);
        var progressStart = progress.TranslatePoint(new Point(), footer);
        if (Math.Abs(connection.TranslatePoint(new Point(), footer).X) > 1 ||
            Math.Abs(progressStart.X - connection.ActualWidth) > 1 || progress.ActualWidth <= 0 ||
            progressStart.X + progress.ActualWidth > footer.ActualWidth + 1 || progress.Text.Contains('\n') ||
            !progress.Focusable || ToolTipService.GetShowsToolTipOnKeyboardFocus(progress) != true ||
            AutomationProperties.GetName(progress) != pasteDetails)
            throw new InvalidOperationException("The source tab's paste progress did not share its left row with full accessible details.");
        tab.SetBroadcastPasteProgress(null);
        if (progress.Visibility != Visibility.Collapsed)
            throw new InvalidOperationException("Completing the source paste left its progress visible.");
        output.ReleaseNativeState();

        static double RowHeight(double fontSizePoints) => Math.Ceiling(new FormattedText("M",
            System.Globalization.CultureInfo.InvariantCulture, FlowDirection.LeftToRight,
            new Typeface("Consolas"), fontSizePoints * 96 / 72, Brushes.White, 1).Height);

        void CheckLayout(Size size, double cellHeight)
        {
            tab.Measure(size);
            tab.Arrange(new Rect(size));
            tab.UpdateLayout();
            SetTerminalTestDpi(tab, surface, 1);
            surface.ScrollToEnd();
            tab.UpdateLayout();
            double chrome = surface.Scroller.ActualHeight - surface.Scroller.ViewportHeight;
            int rows = (int)Math.Floor((size.Height - statusBarHeight - chrome) / cellHeight + 1e-8);
            if (Math.Abs(footer.ActualHeight - statusBarHeight) > 0.01 ||
                Math.Abs(surface.ViewportHeight - (size.Height - statusBarHeight - chrome)) > 0.01)
                throw new InvalidOperationException($"The status bar did not keep its fixed height. Actual {footer.ActualHeight} DIP.");
            var clip = ((RectangleGeometry)surface.Clip).Rect;
            double bottom = surface.TranslatePoint(clip.BottomLeft, surface.Scroller).Y;
            if (Math.Abs(bottom - rows * cellHeight) > 0.01 || surface.VisibleRows().End != output.GetRows().Count)
                throw new InvalidOperationException("The final complete row was not followed by the viewport remainder.");
            if (surface.ViewportHeight - bottom >= 3)
            {
                var bitmap = new RenderTargetBitmap((int)Math.Ceiling(size.Width), (int)Math.Ceiling(size.Height),
                    96, 96, PixelFormats.Pbgra32);
                bitmap.Render(tab);
                var pixel = new byte[4];
                double viewportTop = surface.Scroller.TranslatePoint(new Point(), tab).Y;
                bitmap.CopyPixels(new Int32Rect(8, (int)Math.Ceiling(viewportTop + bottom + 1), 1, 1), pixel, 4, 0);
                if (!pixel.SequenceEqual(new byte[] { 0, 0, 0, 255 }))
                    throw new InvalidOperationException("The bottom remainder did not use the terminal background.");
            }
            foreach (var label in footer.Children.OfType<TextBlock>().Where(item => item.Visibility == Visibility.Visible))
            {
                double top = label.TranslatePoint(new Point(), footer).Y;
                if (Math.Abs(top * 2 + label.ActualHeight - footer.ActualHeight) > 0.01)
                    throw new InvalidOperationException("The status text was not centered vertically.");
            }
        }
    }

    private static void WheelRemaindersBelongToEachTabGroup()
    {
        var left = new TabControl();
        var right = new TabControl();
        foreach (var group in new[] { left, right })
        {
            group.Items.Add(new TabItem());
            group.Items.Add(new TabItem());
            group.SelectedIndex = 0;
        }
        MainWindow.MoveTabSelectionByWheel(left, 60);
        MainWindow.MoveTabSelectionByWheel(right, 60);
        if (left.SelectedIndex != 0 || right.SelectedIndex != 0)
            throw new InvalidOperationException("Partial wheel steps were combined across tab bars.");
        MainWindow.MoveTabSelectionByWheel(right, 60);
        if (left.SelectedIndex != 0 || right.SelectedIndex != 1)
            throw new InvalidOperationException("A full right step moved the other tab bar.");
        MainWindow.MoveTabSelectionByWheel(left, 60);
        if (left.SelectedIndex != 1) throw new InvalidOperationException("The left tab bar lost its partial step.");
        MainWindow.MoveTabSelectionByWheel(left, 60);
        MainWindow.MoveTabSelectionByWheel(left, -60);
        if (left.SelectedIndex != 1) throw new InvalidOperationException("Changing direction caused an early tab change.");
        MainWindow.MoveTabSelectionByWheel(left, -60);
        if (left.SelectedIndex != 0) throw new InvalidOperationException("The reverse wheel step did not wrap to the next tab.");
    }

    private static async Task CheckTerminalSearchMovesAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var tab = new TerminalTab("search-moves-fixture.ttty");
        var host = new Window { Content = tab, Width = 640, Height = 350, ShowInTaskbar = false };
        try
        {
            host.Show();
            host.UpdateLayout();
            var menu = new MenuItem();
            tab.FillPaneCommands(menu);
            menu.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("SplitPanesSide")))
                .RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent));
            host.UpdateLayout();
            var panes = FindControls<TerminalSurface>(tab).ToArray();
            var rows = Enumerable.Range(0, 100).Select(index => new TerminalSnapshot.Row(
                index, index, 0, index is 55 or 59 or 90 ? "match" : "row", false, default, null, null, 0)).ToArray();
            var snapshot = new TerminalSnapshot(rows, false, 0, 0, 80, 24, 0, false, TerminalCursorShape.Block, false, default);
            var render = typeof(TerminalTab).GetMethod("Render",
                System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance,
                [typeof(IReadOnlyList<string>)])!;
            render.Invoke(tab, [snapshot]);
            panes[0].Scroller.ScrollToTop();
            panes[1].Scroller.ScrollToTop();
            host.UpdateLayout();
            panes[0].Focus();
            tab.ShowSearch();
            var query = FindControls<TextBox>(tab).Single(field => field.MaxLength == 1024);
            var next = FindControls<Button>(tab).Single(button => Equals(button.Content, App.Text("NextMatch")));
            var previous = FindControls<Button>(tab).Single(button => Equals(button.Content, App.Text("PreviousMatch")));
            var close = FindControls<Button>(tab).Single(button => Equals(button.Content, App.Text("CloseSearch")));
            var searchField = typeof(TerminalSurface).GetField("search",
                System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance)!;
            int? CurrentRow(TerminalSurface pane) => (searchField.GetValue(pane) as TerminalMatch?)?.StartRow;

            query.Text = "match";
            Click(next);
            Click(next);
            panes[1].Focus();
            await Until(() => CurrentRow(panes[0]) == 59);
            if (CurrentRow(panes[1]) is not null)
                throw new InvalidOperationException("A queued search move changed panes after focus moved.");
            panes[0].Focus();
            Click(previous);
            await Until(() => CurrentRow(panes[0]) == 55);
            await host.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle);
            double prior = panes[0].Scroller.VerticalOffset;
            Click(next);
            query.Text = "row";
            await Until(() => CurrentRow(panes[0]) is null);
            await host.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle);
            if (panes[0].Scroller.VerticalOffset != prior || CurrentRow(panes[1]) is not null)
                throw new InvalidOperationException("A query change scrolled a pane or retained the old move.");
            Click(next);
            Click(close);
            await host.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle);
            if (CurrentRow(panes[0]) is not null || CurrentRow(panes[1]) is not null)
                throw new InvalidOperationException("A pending move survived closing the search bar.");

            var terminal = new TerminalOutput(columns: 80, retainedRowLimit: 100, screenRows: 24);
            try
            {
                host.Width = 560;
                string text = "aaaQ" + new string('a', 35) + "界" + new string('a', 9) + "Q" + new string('a', 24) + "Qaaaa";
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(text));
                var real = terminal.GetRows();
                render.Invoke(tab, [real]);
                panes[0].Scroller.ScrollToTop();
                panes[1].Scroller.ScrollToTop();
                host.UpdateLayout();
                double columnWidth = (panes[0].ActualWidth - 8) / 80;
                panes[0].Scroller.ScrollToHorizontalOffset(40 * columnWidth);
                host.UpdateLayout();
                await Until(() => panes[0].VisibleColumns().First == 40);
                var (left, right) = panes[0].VisibleColumns();
                double otherOffset = panes[1].Scroller.HorizontalOffset;
                if (right <= 50 || right > 75) throw new InvalidOperationException("The horizontal search fixture did not clip the correct cells.");
                ITextProvider provider = (ITextProvider)UIElementAutomationPeer.CreatePeerForElement(panes[0]);
                ITextRangeProvider visible = provider.GetVisibleRanges()[0];
                if (!visible.GetText(-1).StartsWith("界", StringComparison.Ordinal))
                    throw new InvalidOperationException("UI Automation omitted a wide character clipped by the pane edge.");
                double[] rectangles = visible.FindText("界", backward: false, ignoreCase: false)!.GetBoundingRectangles();
                double clippedWidth = columnWidth * VisualTreeHelper.GetDpi(panes[0]).DpiScaleX;
                if (rectangles.Length != 4 || Math.Abs(rectangles[2] - clippedWidth) > 1)
                    throw new InvalidOperationException("The accessibility rectangle was not clipped to the visible half of a wide cell.");

                panes[0].Focus();
                tab.ShowSearch();
                query.Text = "Q";
                Click(next);
                await Until(() => CurrentColumn() == 50);
                if (panes[0].VisibleColumns().First != left)
                    throw new InvalidOperationException("Search scrolled away from the first match already visible in its pane.");
                Click(next);
                await Until(() => CurrentColumn() == 75 && panes[0].VisibleColumns().First == 76 - (right - left));
                if (panes[1].Scroller.HorizontalOffset != otherOffset || CurrentRow(panes[1]) is not null)
                    throw new InvalidOperationException("Horizontal search moved the other pane.");
                Click(close);

                terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes("\r\n" + new string('z', 79) + "Vw"));
                render.Invoke(tab, [terminal.GetRows()]);
                var acrossWrap = provider.DocumentRange.FindText("V", backward: false, ignoreCase: false)!;
                foreach (bool alignToTop in new[] { true, false })
                {
                    panes[0].Scroller.ScrollToHorizontalOffset(0);
                    await Until(() => panes[0].VisibleColumns().First == 0);
                    acrossWrap.ScrollIntoView(alignToTop);
                    await Until(() => panes[0].VisibleColumns().End == 80);
                    if (acrossWrap.GetBoundingRectangles().Length != 4)
                        throw new InvalidOperationException("UI Automation failed to reveal the last character before a soft wrap.");
                }
                terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes("\r\n" + new string('z', 79) + "H\r\nnext"));
                render.Invoke(tab, [terminal.GetRows()]);
                var acrossHardEnd = provider.DocumentRange.FindText("H\n", backward: false, ignoreCase: false)!;
                panes[0].Scroller.ScrollToHorizontalOffset(0);
                await Until(() => panes[0].VisibleColumns().First == 0);
                acrossHardEnd.ScrollIntoView(alignToTop: false);
                await Until(() => panes[0].VisibleColumns().End == 80);
                if (acrossHardEnd.GetBoundingRectangles().Length != 4)
                    throw new InvalidOperationException("A selected hard ending hid the right-edge character.");

                terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes("\r\n" + new string('z', 79) +
                    "K\r\n\r\n\r\n\r\n" + string.Concat(Enumerable.Repeat("after\r\n", 30))));
                var withEmptyRows = terminal.GetRows();
                render.Invoke(tab, [withEmptyRows]);
                int firstCovered = Enumerable.Range(0, withEmptyRows.Count).Single(row => withEmptyRows[row].EndsWith('K'));
                var consecutiveBreaks = provider.DocumentRange.FindText("K\n\n\n\n", backward: false, ignoreCase: false)!;
                foreach (bool alignToTop in new[] { true, false })
                {
                    panes[0].Scroller.ScrollToTop();
                    panes[0].Scroller.ScrollToHorizontalOffset(0);
                    await Until(() => panes[0].VisibleRows().First == 0 && panes[0].VisibleColumns().First == 0);
                    consecutiveBreaks.ScrollIntoView(alignToTop);
                    await Until(() => panes[0].VisibleColumns().End == 80);
                    var covered = panes[0].VisibleRows();
                    if (covered.First > firstCovered || covered.End < firstCovered + 4 ||
                        consecutiveBreaks.GetBoundingRectangles().Length != 4)
                        throw new InvalidOperationException("UI Automation hid part of a range with consecutive hard endings.");
                }

                terminal.Receive(TerminalReceiveSource.Data, "\r\n1234567890J\r\nMIDDLE\r\nE\r\nend"u8);
                var compact = terminal.GetRows();
                render.Invoke(tab, [compact]);
                int compactRow = Enumerable.Range(0, compact.Count).Single(row => compact[row] == "1234567890J");
                var fitting = provider.DocumentRange.FindText("J\nMIDDLE\nE", backward: false, ignoreCase: false)!;
                foreach (bool alignToTop in new[] { false, true })
                {
                    panes[0].Scroller.ScrollToTop();
                    panes[0].Scroller.ScrollToHorizontalOffset(0);
                    await Until(() => panes[0].VisibleRows().First == 0 && panes[0].VisibleColumns().First == 0);
                    fitting.ScrollIntoView(alignToTop);
                    await Until(() => panes[0].VisibleRows().First > 0 && panes[0].VisibleRows().End >= compactRow + 3);
                    await panes[0].Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ContextIdle);
                    if (panes[0].VisibleColumns().First != 0 || fitting.GetBoundingRectangles().Length != 12)
                        throw new InvalidOperationException("UI Automation scrolled horizontally despite all three selected lines fitting.");
                }

                int? CurrentColumn() => searchField.GetValue(panes[0]) is TerminalMatch current
                    ? real.ColumnRange(current.StartRow, current.StartOffset, current.EndOffset).Start : null;
            }
            finally { terminal.ReleaseNativeState(); }

            static void Click(Button button) => button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, button));
            async Task Until(Func<bool> condition)
            {
                while (!condition()) await Task.Delay(10, deadline.Token);
            }
        }
        finally
        {
            await tab.ReleaseRemovedOutputAsync();
            host.Close();
        }
    }

    private static void TerminalSearchFloatsOverThePanes()
    {
        var tab = new TerminalTab("search-overlay-fixture.ttty");
        var host = new Window { Content = tab, Width = 640, Height = 350, ShowInTaskbar = false };
        try
        {
            host.Show();
            host.Activate();
            host.UpdateLayout();
            var query = FindControls<TextBox>(tab).Single(field => field.MaxLength == 1024);
            var close = FindControls<Button>(tab).Single(button => Equals(button.Content, App.Text("CloseSearch")));
            CheckSearch(1, useEscape: true);

            host.Width = 270;
            host.UpdateLayout();
            CheckSearch(1, useEscape: false);
            host.Width = 640;
            host.UpdateLayout();
            var panes = new MenuItem();
            tab.FillPaneCommands(panes);
            var split = panes.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("SplitPanesSide")));
            split.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent));
            host.UpdateLayout();
            CheckSearch(2, useEscape: false);

            void CheckSearch(int paneCount, bool useEscape)
            {
                var views = FindControls<TerminalSurface>(tab).ToArray();
                if (views.Length != paneCount)
                    throw new InvalidOperationException("The search layout fixture has the wrong number of panes.");
                var areas = views.Select(Bounds).ToArray();
                tab.ShowSearch();
                host.UpdateLayout();
                var terminalBounds = new Rect(tab.TerminalArea.TranslatePoint(new Point(), tab), tab.TerminalArea.RenderSize);
                if (!areas.SequenceEqual(views.Select(Bounds)) ||
                    !terminalBounds.Contains(new Rect(query.TranslatePoint(new Point(), tab), query.RenderSize)) ||
                    !terminalBounds.Contains(new Rect(close.TranslatePoint(new Point(), tab), close.RenderSize)))
                    throw new InvalidOperationException("Opening search moved or resized the terminal instead of overlaying it.");
                if (!query.IsKeyboardFocused)
                    throw new InvalidOperationException("Opening the search overlay did not focus the search field.");

                if (useEscape)
                    query.RaiseEvent(new KeyEventArgs(Keyboard.PrimaryDevice, PresentationSource.FromVisual(host),
                        Environment.TickCount, Key.Escape) { RoutedEvent = Keyboard.PreviewKeyDownEvent });
                else close.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                host.UpdateLayout();
                if (query.IsVisible || !areas.SequenceEqual(views.Select(Bounds)) || !views.Any(pane => pane.IsKeyboardFocusWithin))
                    throw new InvalidOperationException("Closing search did not restore terminal input at the same size.");
            }

            Rect Bounds(TerminalSurface pane) => new(pane.Scroller.TranslatePoint(new Point(), tab), pane.Scroller.RenderSize);
        }
        finally { host.Close(); }
    }

    private static async Task TerminalBellFlashesTheWholeStatusBar(string directory)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        string path = Path.Combine(directory, "visual-bell.ttty");
        await ConnectionProfile.CreateTelnet("Visual bell", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port)
            .SaveNewAsync(path, deadline.Token);
        var tab = new TerminalTab(path);
        tab.Resources["WindowBackground"] = Brushes.Navy;
        tab.Resources["WindowForeground"] = Brushes.White;
        var host = new Window { Content = tab, Width = 500, Height = 330, ShowActivated = false, ShowInTaskbar = false };
        var footer = TerminalStatusBar(tab);
        var connection = footer.Children.OfType<TextBlock>().Single(label => label.Visibility == Visibility.Visible);
        tab.SetBroadcastPasteProgress("Destination — 1/2");
        var progress = footer.Children.OfType<TextBlock>().Single(label => label.Text == "Destination — 1/2");
        var connected = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        tab.Connected += _ => connected.TrySetResult();
        var flash = new TaskCompletionSource<(Brush Background, Brush ConnectionText)>(TaskCreationOptions.RunContinuationsAsynchronously);
        var restored = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var foreground = DependencyPropertyDescriptor.FromProperty(TextBlock.ForegroundProperty, typeof(TextBlock));
        void ForegroundChanged(object? sender, EventArgs args)
        {
            if (progress.Foreground == Brushes.Black)
                flash.TrySetResult((footer.Background, connection.Foreground));
            else if (flash.Task.IsCompleted)
                restored.TrySetResult();
        }
        foreground.AddValueChanged(progress, ForegroundChanged);
        try
        {
            host.Show();
            tab.Start();
            using TcpClient peer = await listener.AcceptTcpClientAsync(deadline.Token);
            await connected.Task.WaitAsync(deadline.Token);
            await peer.GetStream().WriteAsync("\a"u8.ToArray(), deadline.Token);
            var colors = await flash.Task.WaitAsync(deadline.Token);
            if (colors.Background != Brushes.White || colors.ConnectionText != Brushes.Black)
                throw new InvalidOperationException("The bell did not flash the whole status bar with readable text.");
            await restored.Task.WaitAsync(deadline.Token);
            if (footer.Background != Brushes.Navy || connection.Foreground != Brushes.White || progress.Foreground != Brushes.White)
                throw new InvalidOperationException("The bell did not restore the status bar's theme colors.");
        }
        finally
        {
            foreground.RemoveValueChanged(progress, ForegroundChanged);
            tab.Disconnect();
            await tab.Completion.WaitAsync(TimeSpan.FromSeconds(5));
            host.Close();
        }
    }

    private static async Task HighlightWaitsForIdleOrViewportChange()
    {
        await CheckHighlightTimeoutOwnershipAsync();
        await CheckHighlightPreservationUnderPressureAsync();
        var surface = new TerminalSurface();
        var secondPane = new TerminalSurface();
        var rules = new TerminalHighlightState();
        var highlight = new TerminalHighlightView(surface.Dispatcher, rules);
        highlight.Attach(surface);
        var tab = new TabControl();
        var panes = new Grid();
        panes.ColumnDefinitions.Add(new ColumnDefinition());
        panes.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(0) });
        panes.Children.Add(surface.Scroller);
        Grid.SetColumn(secondPane.Scroller, 1);
        panes.Children.Add(secondPane.Scroller);
        var terminalTab = new TabItem { Content = panes };
        var otherTab = new TabItem { Content = new TextBlock { Text = "Other" } };
        surface.Scroller.Loaded += (_, _) => surface.SetPresentationEnabled(true);
        surface.Scroller.Unloaded += (_, _) => surface.SetPresentationEnabled(false);
        tab.Items.Add(terminalTab);
        tab.Items.Add(otherTab);
        var window = new Window { Content = tab, Width = 500, Height = 330, ShowActivated = false };
        var terminal = new TerminalOutput(columns: 40, retainedRowLimit: 100, screenRows: 8);
        long cacheBefore = ApplicationResources.SearchCache.Used;
        var errorRule = Guid.NewGuid();
        try
        {
            window.Show();
            terminal.Receive(TerminalReceiveSource.Data, "ERROR\r\n"u8);
            SetSnapshot();
            var initial = new HighlightSet(Guid.NewGuid(), "Test", true,
                [new TerminalHighlightRule(errorRule, "Error", "ERROR", true, false, new(0xFF0000, null, null, null)),
                 new TerminalHighlightRule(Guid.NewGuid(), "Switch", "switch", true, false, new(0x00FF00, null, null, null))]);
            rules.SetRules(initial);
            await WaitForHighlight();
            var quota = ApplicationResources.SearchCache;
            using (quota.Reserve(64L * 1024 * 1024 - quota.Used - 64))
            {
                long reserved = quota.Used;
                rules.SetRules(initial with { Rules = [initial.Rules[0], initial.Rules[1] with { Style = new(0x0000FF, null, null, null) }] });
                if (!CurrentErrorHasHighlight() || quota.Used != reserved)
                    throw new InvalidOperationException("Changing an unrelated style displaced a visible highlight under cache pressure.");
                rules.SetRules(initial);
            }
            for (int i = 0; i < 27; i++)
            {
                terminal.Receive(TerminalReceiveSource.Data, "next ERROR\r\n"u8);
                SetSnapshot();
                await Task.Delay(90);
                if (CurrentErrorHasHighlight())
                    throw new InvalidOperationException($"Continuous output triggered a rule evaluation at update {i}.");
            }
            await WaitForHighlight();

            terminal.Receive(TerminalReceiveSource.Data, "scroll ERROR\r\n"u8);
            SetSnapshot();
            surface.Scroller.ScrollToTop();
            window.UpdateLayout();
            await Task.Delay(170);
            surface.ScrollToEnd();
            window.UpdateLayout();
            await WaitForHighlight(timeoutMilliseconds: 300);

            tab.SelectedItem = otherTab;
            window.UpdateLayout();
            await surface.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.Loaded);
            terminal.Receive(TerminalReceiveSource.Data, "switch ERROR\r\n"u8);
            SetSnapshot();
            tab.SelectedItem = terminalTab;
            window.UpdateLayout();
            await WaitForHighlight(timeoutMilliseconds: 350);

            panes.ColumnDefinitions[1].Width = new GridLength(1, GridUnitType.Star);
            secondPane.UpdateSnapshotPosition(surface.Snapshot!);
            secondPane.SetPresentationEnabled(true);
            highlight.Attach(secondPane);
            window.UpdateLayout();
            secondPane.ScrollToEnd();
            await surface.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ContextIdle);
            var snapshot = surface.Snapshot!;
            if (!secondPane.IsPresentationActive || secondPane.VisibleRows().End < snapshot.CursorRow + 1)
                throw new InvalidOperationException("The second pane did not display the live end.");
            surface.Scroller.ScrollToTop();
            await surface.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ContextIdle);
            if (!CurrentErrorHasHighlight())
                throw new InvalidOperationException("Browsing in one pane discarded the other pane's live highlight.");

            int emptyRow = snapshot.CursorRow - snapshot.ScreenStartRow + 1;
            long deadline = Environment.TickCount64 + 2000;
            while (highlight.CaptureAiRow(emptyRow) is not { Spans.Length: 0 } && Environment.TickCount64 < deadline)
                await Task.Delay(15);
            if (highlight.CaptureAiRow(emptyRow) is not { Spans.Length: 0 })
                throw new InvalidOperationException("A visible row with zero matches was not reported as current.");

            secondPane.SetPresentationEnabled(false);
            await Task.Delay(200);
            if (CurrentErrorHasHighlight() || highlight.CaptureAiRow(emptyRow) is not null)
                throw new InvalidOperationException("A row outside both panes kept or scheduled an AI highlight result.");

            secondPane.SetPresentationEnabled(true);
            window.UpdateLayout();
            await WaitForHighlight();
            rules.Suspend([errorRule]);
            int liveRow = snapshot.CursorRow - snapshot.ScreenStartRow;
            if (highlight.CaptureAiRow(liveRow) is not { } unaffected ||
                unaffected.Spans.Span is not [{ Style.Foreground: 0x00FF00 }])
                throw new InvalidOperationException("Suspending one rule removed the other rule's completed highlight.");
            highlight.Detach(surface);
            highlight.Detach(secondPane);
            if (ApplicationResources.SearchCache.Used > cacheBefore)
                throw new InvalidOperationException("The final pane left the highlight cache's reservation charged.");

            var large = new TerminalOutput(columns: 80, retainedRowLimit: 1200, screenRows: 8);
            try
            {
                byte[] block = Enumerable.Repeat((byte)'x', 1024).ToArray();
                for (int i = 0; i < 63; i++) large.Receive(TerminalReceiveSource.Data, block);
                large.Receive(TerminalReceiveSource.Data, block.AsSpan(0, 1020));
                large.Receive(TerminalReceiveSource.Data, "ERROR\r\n"u8);
                var view = large.GetRows();
                secondPane.UpdateSnapshotPosition(view);
                highlight.Attach(secondPane);
                highlight.SetSnapshot(view);
                secondPane.ScrollToEnd();
                var zeroMatchRow = view.CursorRow - view.ScreenStartRow + 1;
                var waitUntil = Environment.TickCount64 + 2000;
                while (highlight.CaptureAiRow(zeroMatchRow) is null && Environment.TickCount64 < waitUntil)
                    await Task.Delay(15);
                if (highlight.CaptureAiRow(zeroMatchRow) is not { Spans.Length: 0 } ||
                    highlight.CaptureAiRow(zeroMatchRow - 1) is not null)
                    throw new InvalidOperationException("An unevaluated oversized line looked current, or an evaluated empty line looked pending.");
            }
            finally { large.ReleaseNativeState(); }
            await CheckDenseAndWrappedOverlaysAsync();
        }
        finally
        {
            highlight.Detach();
            window.Close();
        }

        void SetSnapshot()
        {
            var snapshot = terminal.GetRows();
            surface.UpdateSnapshotPosition(snapshot);
            highlight.SetSnapshot(snapshot);
            window.UpdateLayout();
        }

        async Task CheckDenseAndWrappedOverlaysAsync()
        {
            highlight.ResetForSession();
            var wrapped = new TerminalOutput(columns: 40, retainedRowLimit: 150, screenRows: 8);
            try
            {
                var dense = new TerminalHighlightRule(Guid.NewGuid(), "Dense", "A", true, false, new(0xFF0000, null, null, null));
                var ending = new TerminalHighlightRule(Guid.NewGuid(), "Last token", "END", true, false, new(0x00FF00, null, null, null));
                var set = new HighlightSet(Guid.NewGuid(), "Wrapped", true, [dense, ending]);
                rules.SetRules(set);
                byte[] block = Enumerable.Repeat((byte)'A', 1024).ToArray();
                for (int part = 0; part < 4; part++) wrapped.Receive(TerminalReceiveSource.Data, block);
                wrapped.Receive(TerminalReceiveSource.Data, "AEND\r\n"u8);
                var view = wrapped.GetRows();
                secondPane.UpdateSnapshotPosition(view);
                highlight.SetSnapshot(view);
                secondPane.ScrollToEnd();
                int blank = view.CursorRow - view.ScreenStartRow + 1;
                await WaitUntil(() => highlight.CaptureAiRow(blank) is { Spans.Length: 0 });
                if (highlight.CaptureAiRow(blank - 1) is not null)
                    throw new InvalidOperationException("A line exceeding the match limit was presented as evaluated.");
                rules.Suspend([dense.Id]);
                await WaitUntil(() => highlight.CaptureAiRow(blank - 1) is { } overlay &&
                    overlay.Spans.Span is [{ Style.Foreground: 0x00FF00 }]);
                long baseline = ApplicationResources.SearchCache.Used;
                rules.SetRules(set with { Rules = [ending with { Pattern = "A+END" }] });
                await WaitUntil(() => highlight.CaptureAiRow(blank - 1) is { Spans.Length: 1 });
                if (ApplicationResources.SearchCache.Used < baseline + 100L * System.Runtime.CompilerServices.Unsafe.SizeOf<TerminalHighlightSpan>())
                    throw new InvalidOperationException("The cache budget did not account for retained wrapped row overlays.");
                highlight.Detach(secondPane);
                if (ApplicationResources.SearchCache.Used > cacheBefore)
                    throw new InvalidOperationException("Releasing wrapped overlays left a cache reservation.");
            }
            finally { wrapped.ReleaseNativeState(); }

            static async Task WaitUntil(Func<bool> ready)
            {
                using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(3));
                while (!ready()) await Task.Delay(15, deadline.Token);
            }
        }

        bool CurrentErrorHasHighlight()
        {
            var snapshot = surface.Snapshot!;
            int lastError = snapshot.CursorRow - 1;
            if (highlight.CaptureAiRow(lastError - snapshot.ScreenStartRow + 1) is not { } overlay) return false;
            foreach (var span in overlay.Spans.Span)
                if (span.Style.Foreground == 0xFF0000) return true;
            return false;
        }

        async Task WaitForHighlight(int timeoutMilliseconds = 2000)
        {
            long deadline = Environment.TickCount64 + timeoutMilliseconds;
            do
            {
                if (CurrentErrorHasHighlight()) return;
                await Task.Delay(15);
            }
            while (Environment.TickCount64 < deadline);
            throw new InvalidOperationException($"Highlight timed out (visible: {surface.IsPresentationActive}, " +
                $"rows: {surface.VisibleRows()}, cursor: {surface.Snapshot?.CursorRow}, " +
                $"offset: {surface.VerticalOffset}, selected: {tab.SelectedItem == terminalTab}).");
        }
    }

    private static async Task CheckHighlightPreservationUnderPressureAsync()
    {
        var terminal = new TerminalOutput(columns: 40, retainedRowLimit: 256, screenRows: 32);
        var surface = new TerminalSurface();
        var window = new Window { ShowActivated = false, Width = 650, Height = 460, Content = surface.Scroller };
        var rules = new TerminalHighlightState();
        var highlight = new TerminalHighlightView(surface.Dispatcher, rules);
        var matching = new TerminalHighlightRule(Guid.NewGuid(), "Error", "ERROR", true, false, new(0xFF0000, null, null, null));
        var unrelated = matching with { Id = Guid.NewGuid(), Name = "Other", Pattern = "NONE" };
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        window.Show();
        try
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(string.Join("\r\n", Enumerable.Repeat("ERROR", 32))));
            surface.SetPresentationEnabled(true);
            highlight.Attach(surface);
            ShowSnapshot();
            surface.ScrollToEnd();
            window.UpdateLayout();
            var visible = surface.VisibleRows();
            if (visible.First == 0 || visible.End != 32)
                throw new InvalidOperationException("The pressure fixture requires both visible and offscreen lines.");
            int count = visible.End - visible.First;
            rules.SetRules(new HighlightSet(Guid.NewGuid(), "Pressure", true, [matching, unrelated]));
            await WaitUntil(() => CurrentRows() == count);
            var quota = ApplicationResources.SearchCache;
            using (quota.Reserve(64L * 1024 * 1024 - quota.Used - 64))
            {
                await TerminalHighlightView.Workers.WaitAsync(deadline.Token);
                try
                {
                    await TerminalHighlightView.Workers.WaitAsync(deadline.Token);
                    try
                    {
                        rules.Suspend([unrelated.Id]);
                        if (CurrentRows() != count)
                            throw new InvalidOperationException("An unrelated suspension discarded completed highlights.");
                        terminal.Receive(TerminalReceiveSource.Data, "\u001b[1;1HX"u8);
                        ShowSnapshot();
                        if (surface.VisibleRows() != visible || CurrentRows() != count)
                            throw new InvalidOperationException("An offscreen edit discarded completed highlights.");
                    }
                    finally { TerminalHighlightView.Workers.Release(); }
                }
                finally { TerminalHighlightView.Workers.Release(); }

                terminal.Receive(TerminalReceiveSource.Data, "\u001b[32;6H!"u8);
                ShowSnapshot();
                if (CurrentRows() != count - 1)
                    throw new InvalidOperationException("A visible edit retained a stale highlight or discarded other rows.");
                await Task.Delay(650, deadline.Token);
                if (CurrentRows() != count - 1)
                    throw new InvalidOperationException("The low cache budget did not leave just the edited row pending.");
            }
            await WaitUntil(() => CurrentRows() == count);

            long displaced = highlight.CaptureAiRow(visible.First + 1)!.Value.Id;
            terminal.Receive(TerminalReceiveSource.Data, "\u001b[2;1H\u001b[M"u8);
            ShowSnapshot();
            if (surface.VisibleRows() != visible || surface.Snapshot!.DisplayIdentity(visible.First - 1).Id != displaced)
                throw new InvalidOperationException("The deleted row did not move an existing highlight above the viewport.");
            if (highlight.CaptureAiRow(visible.First) is not null)
                throw new InvalidOperationException("A row moved outside the only viewport retained its AI highlight.");
            await Task.Delay(650, deadline.Token);
            if (highlight.CaptureAiRow(visible.First) is not null)
                throw new InvalidOperationException("Reading an offscreen row scheduled evaluation outside the viewport.");
            surface.Scroller.ScrollToTop();
            await WaitUntil(() => highlight.CaptureAiRow(visible.First) is { } row && row.Id == displaced && row.Spans.Length == 1);

            int CurrentRows() => Enumerable.Range(visible.First + 1, count).Count(row =>
                highlight.CaptureAiRow(row) is { } item && item.Spans.Span is [{ Style.Foreground: 0xFF0000 }]);
        }
        finally { highlight.Detach(); window.Close(); terminal.ReleaseNativeState(); }

        void ShowSnapshot()
        {
            var snapshot = terminal.GetRows();
            surface.UpdateSnapshotPosition(snapshot);
            highlight.SetSnapshot(snapshot);
            window.UpdateLayout();
        }

        async Task WaitUntil(Func<bool> ready)
        {
            while (!ready()) await Task.Delay(15, deadline.Token);
        }
    }

    private static async Task CheckHighlightTimeoutOwnershipAsync()
    {
        string text = new string('a', 12_000) + "!";
        var line = new TerminalSnapshot.Row(1, 1, 0, text, false, default, null, null, 0);
        var snapshot = new TerminalSnapshot([line], false, 0, 0, 80, 1, 0, false, TerminalCursorShape.Block, false, default);
        foreach (string transition in new[] { "viewport", "session", "rules" })
        {
            var dispatcher = Dispatcher.CurrentDispatcher;
            var state = new TerminalHighlightState();
            var view = new TerminalHighlightView(dispatcher, state);
            var pane = new TerminalSurface();
            var rule = new TerminalHighlightRule(Guid.NewGuid(), "Timeout fixture", "^(a+)+$", true, false, new(0xFF0000, null, null, null));
            var set = new HighlightSet(Guid.NewGuid(), "Timeout fixture", true, [rule]);
            int warnings = 0;
            state.Changed += change => { if (change == HighlightChange.Suspension) warnings++; };
            state.SetRules(set);
            view.Attach(pane);
            view.SetSnapshot(snapshot);
            const System.Reflection.BindingFlags flags =
                System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.NonPublic;
            typeof(TerminalHighlightView).GetField("visible", flags)!.SetValue(view, new[] { (0, 1) });
            typeof(TerminalHighlightView).GetMethod("Queue", flags)!.Invoke(view, [true]);
            using var continuation = new ManualResetEventSlim();
            void Posted(object? _, DispatcherHookEventArgs args)
            {
                if (args.Operation.Priority == DispatcherPriority.Normal && !dispatcher.CheckAccess()) continuation.Set();
            }
            dispatcher.Hooks.OperationPosted += Posted;
            try
            {
                var evaluation = (Task)typeof(TerminalHighlightView).GetMethod("UpdateAsync", flags)!.Invoke(view, [])!;
                if (!continuation.Wait(TimeSpan.FromSeconds(4)))
                    throw new InvalidOperationException("The regex worker did not queue its result.");
                if (transition == "viewport") view.Detach(pane);
                else if (transition == "session") { view.ResetForSession(); state.Resume(); state.SetRules(set); }
                else state.SetRules(set with { Rules = [rule with { Pattern = "safe" }] });
                await evaluation.WaitAsync(TimeSpan.FromSeconds(4));
                bool sameSessionAndRules = transition == "viewport";
                if (state.Suspended.Contains(rule.Id) != sameSessionAndRules || warnings != (sameSessionAndRules ? 1 : 0))
                    throw new InvalidOperationException("A timeout did not follow the session and rule revision that owned it.");
            }
            finally
            {
                dispatcher.Hooks.OperationPosted -= Posted;
                view.Detach();
            }
        }
    }

    private static void Equal(string actual, string expected)
    {
        if (actual != expected) throw new InvalidOperationException($"Expected [{expected}], got [{actual}].");
    }
}
