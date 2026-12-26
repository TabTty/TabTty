using System.ComponentModel;
using System.Text;
using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Provider;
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
            if (args is ["--highlight-comparison", var cyclePath, var highlightReport])
            {
                RunScenario(application.Dispatcher, () => HighlightComparison(cyclePath, highlightReport));
                return 0;
            }
            if (args is ["--highlight-stability"])
            {
                RunScenario(application.Dispatcher, CheckHighlightStability);
                return 0;
            }
            if (args is ["--highlight-ai"])
            {
                RunScenario(application.Dispatcher, () => CheckAiHighlightCoverageAsync(application, settingsDirectory));
                Console.WriteLine("PASS AI highlight coverage");
                return 0;
            }
            if (args is ["--highlight-schedule"])
            {
                RunScenario(application.Dispatcher, HighlightWaitsForIdleOrViewportChange);
                Console.WriteLine("PASS highlight scheduling");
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
        var searchClock = new HistoryClock();
        var tab = new TerminalTab("search-moves-fixture.ttty") { SearchClock = searchClock };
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

            // Identify the status by its localized pending text before the count can replace it.
            TextBlock? searchStatus = null;
            await WithSearchWorkersHeldAsync(deadline.Token, () =>
            {
                query.Text = "match";
                searchStatus = FindControls<TextBlock>(tab.TerminalArea)
                    .Single(label => label.IsVisible && label.Text == App.Text("Searching"));
            });
            bool ShowsSearchCount(string expected) => searchStatus is { IsVisible: true } && searchStatus.Text == expected;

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

            await CheckSearchAfterReconnectAsync();
            await CheckPendingSearchCountAsync();
            await CheckSearchAfterIdenticalRewriteAsync();
            await CheckSearchAcrossMarkBoundaryAsync();
            await CheckSearchMoveAfterOutlineLossAsync(moveMark: false);
            await CheckSearchMoveAfterOutlineLossAsync(moveMark: true);
            await CheckSearchMoveDuringReflowAsync(backwards: false);
            await CheckSearchMoveDuringReflowAsync(backwards: true);
            await CheckHistorySearchDuringReflowAsync();
            deadline.CancelAfter(TimeSpan.FromSeconds(8));
            await CheckQueuedSearchAfterScrollingAsync();
            await CheckInterruptedSearchPrefetchAsync();
            await CheckSearchPrefetchAfterWrapAsync(resize: false);
            await CheckSearchPrefetchAfterWrapAsync(resize: true);
            await CheckCappedSearchDuringOutputAsync();
            await CheckSearchDuringLiveOutputAsync();
            await CheckCappedSearchAcrossPanesAsync();
            await CheckCappedSearchAfterInsertAsync();
            await CheckCappedSearchColumnsAsync();
            deadline.CancelAfter(TimeSpan.FromSeconds(8));
            await CheckSearchPrefetchAfterEvictionAsync();
            await CheckIndependentSearchPrefetchAsync();
            await CheckCappedSearchReflowAsync(duringSearch: false);
            await CheckCappedSearchReflowAsync(duringSearch: true);
            await CheckCappedSearchCombiningMarkAsync(duringSearch: true);
            await CheckCappedSearchCombiningMarkAsync(duringSearch: false);
            foreach (int width in new[] { 4, 5, 3 }) await CheckReflowedSearchRewriteAsync(width);
            // The visible scan needs workspace while the previous tab
            // holds speculative rule colors. The count uses its own scan.
            await CheckSearchOverPrefetchAsync(512 * 1024, 5001);
            await CheckSearchOverPrefetchAsync(1024 * 1024, 10000);
            await CheckSearchDuringPrefetchAsync();
            await CheckSearchMemoryRecoveryAsync();

            async Task CheckQueuedSearchAfterScrollingAsync()
            {
                var terminal = new TerminalOutput(columns: 80, retainedRowLimit: 100, screenRows: 60);
                var history = panes[0];
                var yellow = Color.FromRgb(255, 213, 79);
                try
                {
                    terminal.Receive(TerminalReceiveSource.Data, "row\r\nB\u001b[60;1HX"u8);
                    render.Invoke(tab, [terminal.GetRows()]);
                    query.Clear();
                    tab.ShowSearch();
                    panes[1].SetPresentationEnabled(false);
                    history.ScrollToRow(0);
                    host.UpdateLayout();
                    await WithSearchWorkersHeldAsync(deadline.Token, () =>
                    {
                        query.Text = "B";
                        history.ScrollToRow(1);
                        host.UpdateLayout();
                        if (history.VisibleRows().First != 1)
                            throw new InvalidOperationException("Expected B at the top after scrolling one row.");
                        searchClock.Advance(20);
                    });
                    await DrainSearchColorsAsync();
                    CheckHighlightedCells(history, yellow, []);
                    searchClock.Advance(79);
                    await tab.UpdateSearchIfDueAsync();
                    CheckHighlightedCells(history, yellow, []);
                    searchClock.Advance(1);
                    await tab.UpdateSearchIfDueAsync();
                    CheckHighlightedCells(history, yellow, [(1, 0)]);
                    Click(close);
                }
                finally
                {
                    panes[1].SetPresentationEnabled(true);
                    terminal.ReleaseNativeState();
                }
            }

            async Task CheckInterruptedSearchPrefetchAsync()
            {
                var terminal = new TerminalOutput(columns: 80, retainedRowLimit: 2400, screenRows: 24);
                var upper = panes[0];
                var lower = panes[1];
                try
                {
                    host.Height = 900;
                    var text = string.Join("\r\n", Enumerable.Range(1, 2400).Select(row => row == 2021 ? "B" : "x"));
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(text));
                    render.Invoke(tab, [terminal.GetRows()]);
                    query.Clear();
                    tab.ShowSearch();
                    host.UpdateLayout();
                    foreach (var pane in panes)
                    {
                        double height = pane.DesiredSize.Height / 2400;
                        pane.Scroller.Height = 20 * height + pane.Scroller.ActualHeight - pane.ViewportHeight;
                    }
                    upper.ScrollToRow(400);
                    lower.ScrollToRow(2000);
                    host.UpdateLayout();
                    if (upper.VisibleRows() != (400, 420) || lower.VisibleRows() != (2000, 2020))
                        throw new InvalidOperationException($"Expected separate 20-row panes, got {upper.VisibleRows()} and {lower.VisibleRows()}.");

                    // The first 256 candidates all belong to the upper
                    // pane. Invalidate only those, before publication.
                    await StartSearchPrefetchAsync(() =>
                    {
                        upper.ScrollToRow(1000);
                        host.UpdateLayout();
                    });
                    await DrainSearchColorsAsync();
                    await DrainSearchColorsAsync();
                    lower.ScrollToRow(2001);
                    host.UpdateLayout();
                    CheckHighlightedCells(lower, Color.FromRgb(255, 213, 79), [(2020, 0)]);
                    CheckHighlightedCells(upper, Color.FromRgb(255, 213, 79), []);
                    Click(close);
                }
                finally
                {
                    foreach (var pane in panes) pane.Scroller.Height = double.NaN;
                    host.Height = 350;
                    host.UpdateLayout();
                    terminal.ReleaseNativeState();
                }
            }

            async Task CheckSearchPrefetchAfterWrapAsync(bool resize)
            {
                var terminal = new TerminalOutput(columns: 80, retainedRowLimit: 450, screenRows: 30);
                var history = panes[0];
                int target = resize ? 162 : 163;
                try
                {
                    panes[1].SetPresentationEnabled(false);
                    host.Height = 1300;
                    Display(string.Join("\r\n", Enumerable.Range(1, 450)
                        .Where(row => !resize || row != 252)
                        .Select(row => row == target + 1 ? "B" : resize && row == 251 ? new string('x', 81) : "x")));
                    query.Clear();
                    tab.ShowSearch();
                    host.UpdateLayout();
                    double height = history.DesiredSize.Height / 450;
                    history.Scroller.Height = 30 * height + history.Scroller.ActualHeight - history.ViewportHeight;
                    host.UpdateLayout();
                    history.ScrollToRow(400);
                    host.UpdateLayout();
                    if (history.VisibleRows() != (400, 430) || history.Snapshot!.IsSoftWrapped(430))
                        throw new InvalidOperationException($"Expected rows 401–430 and a hard break after row 431, got {history.VisibleRows()}.");
                    // With independent rows, joining 431 and 432 moves
                    // row 164 from the 257th to the 256th candidate.
                    // A width change can shift the distances as well.
                    await StartSearchPrefetchAsync(() =>
                    {
                        if (resize)
                        {
                            terminal.Resize(81, 30);
                            Display("");
                            if (history.VisibleRows() != (399, 429) || history.Snapshot![target] != "B")
                                throw new InvalidOperationException($"Expected reflow before the viewport, got {history.VisibleRows()}.");
                            return;
                        }
                        Display("\u001b[11;80Hyy");
                        if (history.VisibleRows() != (400, 430) || !history.Snapshot!.IsSoftWrapped(430) ||
                            history.Snapshot[target] != "B")
                            throw new InvalidOperationException("Expected only the offscreen rows to change.");
                    });
                    await DrainSearchColorsAsync();
                    history.ScrollToRow(target);
                    host.UpdateLayout();
                    CheckHighlightedCells(history, Color.FromRgb(255, 213, 79), [(target, 0)]);
                    Click(close);
                }
                finally
                {
                    panes[1].SetPresentationEnabled(true);
                    history.Scroller.Height = double.NaN;
                    host.Height = 350;
                    host.UpdateLayout();
                    terminal.ReleaseNativeState();
                }

                void Display(string text)
                {
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(text));
                    render.Invoke(tab, [terminal.GetRows()]);
                    host.UpdateLayout();
                }
            }

            async Task StartSearchPrefetchAsync(Action beforePublication)
            {
                // Allow the visible evaluation and count to complete,
                // but leave no spare worker for prefetch until requested.
                await TerminalHighlightView.Workers.WaitAsync(deadline.Token);
                try
                {
                    query.Text = "B";
                    await Until(() => ShowsSearchCount("1"));
                    await tab.UpdateSearchIfDueAsync();
                }
                finally { TerminalHighlightView.Workers.Release(); }
                searchClock.Advance(20);
                await BeforeWorkerPublicationAsync(host.Dispatcher, tab.UpdateSearchIfDueAsync, beforePublication);
            }

            async Task CheckCappedSearchDuringOutputAsync()
            {
                var terminal = new TerminalOutput(columns: 1024, retainedRowLimit: 200, screenRows: 60);
                var live = panes[1];
                var yellow = Color.FromRgb(255, 213, 79);
                try
                {
                    string hidden = new string(' ', 100) + new string('B', 920) + "\r\n";
                    Display(string.Concat(Enumerable.Repeat(hidden, 11)) + "\u001b[60;1HB1");
                    query.Clear();
                    tab.ShowSearch();
                    panes[0].ScrollToRow(0);
                    live.ScrollToEnd();
                    host.UpdateLayout();
                    var history = panes[0];
                    if (history.VisibleRows().End < 11 || history.VisibleColumns().End > 100 ||
                        history.VisibleRows().End + 10 * history.PageRowCount < 60)
                        throw new InvalidOperationException("Expected 10,120 clipped hits and the live line in prefetch range.");
                    query.Text = "B";
                    await Until(CappedCount);
                    await DrainSearchColorsAsync();
                    CheckHighlightedCells(live, yellow, [(59, 0)]);
                    for (int step = 0; step < 4; step++)
                    {
                        searchClock.Advance(50);
                        Display(step % 2 == 0 ? "\r\u001b[2KB2" : "\r\u001b[2KB1");
                        await DrainSearchColorsAsync();
                        CheckHighlightedCells(live, yellow, []);
                    }
                    searchClock.Advance(100);
                    await DrainSearchColorsAsync();
                    CheckHighlightedCells(live, yellow, [(59, 0)]);
                    Click(close);
                }
                finally { terminal.ReleaseNativeState(); }

                void Display(string text)
                {
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(text));
                    render.Invoke(tab, [terminal.GetRows()]);
                    host.UpdateLayout();
                }
            }

            async Task CheckSearchDuringLiveOutputAsync()
            {
                var terminal = new TerminalOutput(columns: 80, retainedRowLimit: 1200, screenRows: 24);
                var history = panes[0];
                var yellow = Color.FromRgb(255, 213, 79);
                try
                {
                    host.Height = 200;
                    Display(string.Concat(Enumerable.Range(0, 100).Select(row => row == 25 ? "B\r\n" : "x\r\n")));
                    history.ScrollToRow(0);
                    host.UpdateLayout();
                    int distance = 10 * history.PageRowCount;
                    int above = 350 - distance;
                    int below = 350 + history.VisibleRows().End + distance - 1;
                    int[] matches = [above - 1, above, 350, below, below + 1, 640];
                    Display(string.Join("\r\n", Enumerable.Range(100, 900)
                        .Select(row => matches.Contains(row) ? "B" : "x")));
                    panes[1].ScrollToEnd();
                    host.UpdateLayout();
                    query.Clear();
                    tab.ShowSearch();
                    // Leave one worker for the visible pass and count.
                    // Prefetch must not take the last free worker.
                    await TerminalHighlightView.Workers.WaitAsync(deadline.Token);
                    try
                    {
                        query.Text = "B";
                        await Until(() => ShowsSearchCount("7"));
                        await tab.UpdateSearchIfDueAsync();
                        Move(25);
                        CheckHighlightedCells(history, yellow, []);
                    }
                    finally { TerminalHighlightView.Workers.Release(); }
                    history.ScrollToRow(350);
                    host.UpdateLayout();
                    CheckHighlightedCells(history, yellow, []);
                    for (int i = 0; i < 3; i++)
                    {
                        searchClock.Advance(33);
                        Display($"\r{i}");
                        await tab.UpdateSearchIfDueAsync();
                        CheckHighlightedCells(history, yellow, []);
                    }
                    searchClock.Advance(1);
                    await tab.UpdateSearchIfDueAsync();
                    CheckHighlightedCells(history, yellow, [(350, 0)]);
                    if (!ShowsSearchCount(App.Text("Searching")))
                        throw new InvalidOperationException("The stationary pane required a full recount.");
                    await DrainSearchColorsAsync();
                    Move(below);
                    CheckHighlightedCells(history, yellow, [(below, 0)]);
                    Move(350);
                    searchClock.Advance(100);
                    await DrainSearchColorsAsync();
                    await DrainSearchColorsAsync();
                    Move(above - 1);
                    CheckHighlightedCells(history, yellow, [(above, 0)]);
                    Move(640);
                    Move(350);
                    CheckHighlightedCells(history, yellow, []);

                    // Leaving every scope also discards work still waiting
                    // to be published, even when the pane returns at once.
                    query.Clear();
                    await WithSearchWorkersHeldAsync(deadline.Token, () => query.Text = "B",
                        beforePublication: () => { Move(640); Move(350); });
                    await DrainSearchColorsAsync();
                    CheckHighlightedCells(history, yellow, []);
                    searchClock.Advance(100);
                    await DrainSearchColorsAsync();
                    CheckHighlightedCells(history, yellow, [(350, 0)]);
                    history.SetPresentationEnabled(false);
                    history.SetPresentationEnabled(true);
                    host.UpdateLayout();
                    CheckHighlightedCells(history, yellow, []);

                    // A recount after an offscreen edit does not start
                    // another prefetch on the two stationary history panes.
                    Move(950);
                    panes[1].ScrollToRow(0);
                    host.UpdateLayout();
                    searchClock.Advance(100);
                    await DrainSearchColorsAsync();
                    await DrainSearchColorsAsync();
                    Display("\rB");
                    searchClock.Advance(100);
                    await DrainSearchColorsAsync();
                    if (!ShowsSearchCount("8")) throw new InvalidOperationException("Recount omitted a distant B.");
                    Move(999);
                    CheckHighlightedCells(history, yellow, []);
                    Click(close);

                    void Move(int row)
                    {
                        history.ScrollToRow(row);
                        host.UpdateLayout();
                    }
                }
                finally
                {
                    host.Height = 350;
                    host.UpdateLayout();
                    terminal.ReleaseNativeState();
                }

                void Display(string text)
                {
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(text));
                    render.Invoke(tab, [terminal.GetRows()]);
                    host.UpdateLayout();
                }
            }

            async Task CheckSearchPrefetchAfterEvictionAsync()
            {
                var terminal = new TerminalOutput(columns: 100, retainedRowLimit: 621, screenRows: 24);
                var history = panes[0];
                try
                {
                    panes[1].SetPresentationEnabled(false);
                    host.Height = 540;
                    string full = new('B', 100);
                    Display(string.Join("\r\n", Enumerable.Range(1, 621)
                        .Select(row => row is >= 101 and <= 200 ? full : row == 401 ? "B" : "x")));
                    query.Clear();
                    tab.ShowSearch();
                    host.UpdateLayout();
                    double rowHeight = history.DesiredSize.Height / 621;
                    history.Scroller.Height = 20 * rowHeight + history.Scroller.ActualHeight - history.ViewportHeight;
                    // Starting at row 402 evicts all the earlier matches.
                    // At 300 they stay in range, but row 401 now outranks
                    // the farthest one even with the cache still full.
                    foreach (var (destination, inspect) in new[] { (401, 400), (299, 400), (299, 100) })
                    {
                        Move(200);
                        if (history.PageRowCount != 20 || history.VisibleRows() != (200, 220))
                            throw new InvalidOperationException($"Expected rows 201–220, got {history.VisibleRows()}.");
                        await SearchThenScrollAsync(destination);
                        Move(inspect);
                        var yellow = Color.FromRgb(255, 213, 79);
                        if (inspect == 400)
                            CheckHighlightedCells(history, yellow, [(400, 0)]);
                        else if (!DrawsBackground(history, yellow, 100, 0, 99))
                            throw new InvalidOperationException("Expected only the last B of row 101 to lose its color.");
                        query.Clear();
                    }

                    // Replace all 621 rows. The final B on a 130-row
                    // logical line is either one row away or tied with
                    // row 100, depending on where its first fragment lies.
                    foreach (int start in new[] { 221, 321 })
                    {
                        Display("\r\n" + string.Join("\r\n", Enumerable.Range(1, 492)
                            .Select(row => row is >= 100 and <= 199 ? full :
                                row == start ? new string('x', 129 * 100) + "B" : "x")));
                        Move(99);
                        int last = start + 128;
                        if (history.VisibleRows() != (99, 119) || history.Snapshot![last] != "B" ||
                            !history.Snapshot.IsSoftWrapped(last - 1) || history.Snapshot.IsSoftWrapped(start - 2))
                            throw new InvalidOperationException($"Expected a wrapped line from row {start} through {last + 1}.");
                        await SearchThenScrollAsync(200);
                        var yellow = Color.FromRgb(255, 213, 79);
                        if (start == 221)
                        {
                            Move(349);
                            CheckHighlightedCells(history, yellow, [(349, 0)]);
                        }
                        else
                        {
                            Move(99);
                            if (!DrawsBackground(history, yellow, 99, 0, 100))
                                throw new InvalidOperationException("Row 321 displaced an equally distant, earlier match on row 100.");
                        }
                        query.Clear();
                    }
                    Click(close);
                }
                finally
                {
                    history.Scroller.Height = double.NaN;
                    host.Height = 350;
                    panes[1].SetPresentationEnabled(true);
                    host.UpdateLayout();
                    terminal.ReleaseNativeState();
                }

                async Task SearchThenScrollAsync(int destination)
                {
                    query.Text = "B";
                    await Until(CappedCount);
                    // Both 200-row prefetch ranges may need several batches.
                    await DrainSearchColorsAsync();
                    await DrainSearchColorsAsync();
                    Move(destination);
                    if (history.VisibleRows() != (destination, destination + 20))
                        throw new InvalidOperationException($"Unexpected search viewport {history.VisibleRows()}.");
                    searchClock.Advance(100);
                    await DrainSearchColorsAsync();
                    await DrainSearchColorsAsync();
                }

                void Display(string text)
                {
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(text));
                    render.Invoke(tab, [terminal.GetRows()]);
                }

                void Move(int row)
                {
                    history.ScrollToRow(row);
                    host.UpdateLayout();
                }
            }

            async Task CheckIndependentSearchPrefetchAsync()
            {
                var terminal = new TerminalOutput(columns: 160, retainedRowLimit: 3000, screenRows: 24);
                var upper = panes[0];
                var lower = panes[1];
                var yellow = Color.FromRgb(255, 213, 79);
                try
                {
                    tab.Zoom(-16);
                    host.Width = 1500;
                    host.Height = 700;
                    string full = new('B', 160);
                    string block = string.Concat(Enumerable.Repeat(full + "\r\n", 62)) + new string('B', 80) + "\r\n";
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(block +
                        string.Concat(Enumerable.Repeat("g\r\n", 2336)) + "B"));
                    render.Invoke(tab, [terminal.GetRows()]);
                    query.Clear();
                    tab.ShowSearch();
                    host.UpdateLayout();
                    double height = lower.DesiredSize.Height / 2400;
                    lower.Scroller.Height = 20 * height + lower.Scroller.ActualHeight - lower.ViewportHeight;

                    await FreeSpaceAsync(1200);
                    Move(lower, 2380);
                    CheckHighlightedCells(lower, yellow, []);
                    searchClock.Advance(99);
                    await tab.UpdateSearchIfDueAsync();
                    CheckHighlightedCells(lower, yellow, []);
                    searchClock.Advance(1);
                    await DrainSearchColorsAsync();
                    CheckHighlightedCells(lower, yellow, [(2399, 0)]);

                    await FreeSpaceAsync(1200);
                    Move(lower, 2378);
                    await FinishPassAsync();
                    Move(lower, 2380);
                    CheckHighlightedCells(lower, yellow, [(2399, 0)]);

                    // An overlapping upper pass can still supply this B.
                    await FreeSpaceAsync(2100);
                    Move(lower, 2380);
                    CheckHighlightedCells(lower, yellow, [(2399, 0)]);

                    // The lower B is now cached. Let 10,000 new upper
                    // matches compete with it, then move all or part of
                    // that batch out of scope. At row 500 they stay in
                    // scope but are farther away than the lower B.
                    foreach (int destination in new[] { 1200, 10 * upper.PageRowCount + 1, 500 })
                    {
                        Move(lower, 2379);
                        Move(upper, 1200);
                        await FinishPassAsync();
                        Move(upper, 0);
                        searchClock.Advance(100);
                        await BeforeWorkerPublicationAsync(host.Dispatcher, tab.UpdateSearchIfDueAsync,
                            () => Move(upper, destination));
                        Move(lower, 2380);
                        CheckHighlightedCells(lower, yellow, [(2399, 0)]);
                        if (destination != 1200)
                        {
                            Move(upper, 1);
                            if (!DrawsBackground(upper, yellow, 1, 0, 160))
                                throw new InvalidOperationException("Discarding superseded search hits lost the retained rows.");
                        }
                    }

                    // Leave the lower B cached while the upper pane queues
                    // work. A reflow moves that B beyond the original end.
                    Move(lower, 2379);
                    Move(upper, 1200);
                    await FinishPassAsync();
                    Move(upper, 150);
                    searchClock.Advance(100);
                    Task pending = Task.CompletedTask;
                    await WithSearchWorkersHeldAsync(deadline.Token, () =>
                    {
                        pending = tab.UpdateSearchIfDueAsync();
                        if (pending.IsCompleted) throw new InvalidOperationException("Expected search to wait for a worker.");
                        terminal.Resize(80, 24);
                        render.Invoke(tab, [terminal.GetRows()]);
                        host.UpdateLayout();
                    });
                    await pending.WaitAsync(deadline.Token);
                    int last = lower.Snapshot!.Count - 1;
                    if (last < 2400 || lower.Snapshot[last] != "B")
                        throw new InvalidOperationException("Expected the final B to move beyond the old snapshot.");
                    Move(lower, last - 19);
                    CheckHighlightedCells(lower, yellow, [(last, 0)]);
                    Click(close);
                }
                finally
                {
                    lower.Scroller.Height = double.NaN;
                    host.Width = 640;
                    host.Height = 350;
                    tab.Zoom(0);
                    host.UpdateLayout();
                    terminal.ReleaseNativeState();
                }

                async Task FreeSpaceAsync(int destination)
                {
                    query.Clear();
                    Move(upper, 0);
                    Move(lower, 2379);
                    if (upper.VisibleRows().End < 63 || upper.VisibleColumns() is not (0, >= 160))
                        throw new InvalidOperationException("Expected 10,000 upper matches and one B just below the lower viewport.");
                    query.Text = "B";
                    await Until(CappedCount);
                    await FinishPassAsync();
                    if (!Enumerable.Range(0, 62).All(row => DrawsBackground(upper, yellow, row, 0, 160)) ||
                        !DrawsBackground(upper, yellow, 62, 0, 80))
                        throw new InvalidOperationException("Expected all 10,000 upper matches to be cached.");
                    Move(upper, destination);
                    var (first, end) = upper.VisibleRows();
                    int distance = 10 * upper.PageRowCount;
                    if (first - distance < 63 || end > 2399 ||
                        (destination == 1200 ? end + distance > 2379 - 10 * lower.PageRowCount : end + distance < 2400))
                        throw new InvalidOperationException("Unexpected upper prefetch range after scrolling.");
                    await FinishPassAsync();
                    if (lower.VisibleRows() != (2379, 2399))
                        throw new InvalidOperationException("Moving the upper pane moved the lower viewport.");
                }

                async Task FinishPassAsync()
                {
                    searchClock.Advance(100);
                    // Two passes per drain cover both panes' ten-page
                    // ranges. Advance the clock for any worker retries.
                    for (int batch = 0; batch < 5; batch++)
                    {
                        searchClock.Advance(20);
                        await DrainSearchColorsAsync();
                    }
                    host.UpdateLayout();
                }

                void Move(TerminalSurface pane, int row)
                {
                    pane.ScrollToRow(row);
                    host.UpdateLayout();
                    var rows = pane.VisibleRows();
                    if (rows.First != row || pane == lower && rows.End != row + 20)
                        throw new InvalidOperationException($"Expected a viewport starting at {row}, got {rows}.");
                }
            }

            async Task CheckCappedSearchAcrossPanesAsync()
            {
                var terminal = new TerminalOutput(columns: 160, retainedRowLimit: 3000, screenRows: 24);
                try
                {
                    tab.Zoom(-16);
                    host.Width = 1500;
                    host.Height = 700;
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(
                        string.Concat(Enumerable.Repeat(new string('B', 160) + "\r\n", 64))));
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(
                        string.Concat(Enumerable.Repeat("g\r\n", 2335)) + "B"));
                    render.Invoke(tab, [terminal.GetRows()]);
                    query.Clear();
                    tab.ShowSearch();
                    panes[1].ScrollToEnd();
                    foreach (int destination in new[] { 100, 1200 })
                    {
                        panes[0].ScrollToRow(0);
                        host.UpdateLayout();
                        if (panes[0].VisibleRows().End < 64 || panes[0].VisibleColumns().End < 160 ||
                            panes[1].VisibleRows().End != 2400)
                            throw new InvalidOperationException("Expected 10,240 earlier visible hits before the last B.");
                        query.Text = "B";
                        await Until(CappedCount);
                        await DrainSearchColorsAsync();
                        CheckHighlightedCells(panes[1], Color.FromRgb(255, 213, 79), []);
                        long retainedBytes = ApplicationResources.SearchCache.Used;
                        // The first block remains in prefetch range at row
                        // 100, then leaves every pane's scope at row 1200.
                        panes[0].ScrollToRow(destination);
                        host.UpdateLayout();
                        searchClock.Advance(100);
                        await ExpectYellowAsync(panes[1], 2399, 0);
                        if (destination == 1200)
                        {
                            await DrainSearchColorsAsync();
                            if (ApplicationResources.SearchCache.Used > retainedBytes - 1024 * 1024)
                                throw new InvalidOperationException("Leaving the dense block did not release its cached ranges.");
                        }
                        query.Clear();
                    }
                    Click(close);
                }
                finally
                {
                    host.Width = 640;
                    host.Height = 350;
                    tab.Zoom(0);
                    host.UpdateLayout();
                    terminal.ReleaseNativeState();
                }
            }

            async Task CheckCappedSearchAfterInsertAsync()
            {
                var terminal = new TerminalOutput(columns: 200, retainedRowLimit: 300, screenRows: 300);
                var first = panes[0];
                var last = panes[1];
                var yellow = Color.FromRgb(255, 213, 79);
                try
                {
                    tab.Zoom(-16);
                    host.Width = 900;
                    host.Height = 1150;
                    string block = string.Concat(Enumerable.Repeat(new string('B', 100) + "\r\n", 100));
                    Display(block + "\u001b[300;1HB");
                    query.Clear();
                    tab.ShowSearch();
                    first.ScrollToRow(0);
                    last.ScrollToEnd();
                    host.UpdateLayout();
                    double width = (first.DesiredSize.Width - 8) / 200;
                    first.Scroller.Width = 100.5 * width + 8 + first.Scroller.ActualWidth - first.Scroller.ViewportWidth;
                    host.UpdateLayout();
                    if (first.VisibleRows() is not (0, >= 102) || first.VisibleColumns() != (0, 100) ||
                        last.VisibleRows() is not (>= 102, 300))
                        throw new InvalidOperationException($"Expected 10,000 visible hits before the last B, got {first.VisibleRows()}, {first.VisibleColumns()}, {last.VisibleRows()}.");
                    query.Text = "B";
                    await Until(CappedCount);
                    await DrainSearchColorsAsync();
                    CheckHighlightedCells(last, yellow, []);
                    if (!DrawsBackground(first, yellow, 0, 0, 100))
                        throw new InvalidOperationException("The initial row of 100 matches was not fully highlighted.");

                    // ICH retains all 10,000 hits, but one crosses the edge.
                    // DCH brings it back ahead of the other pane's B.
                    Display("\u001b[H\u001b[@");
                    if (first.Snapshot![0] != " " + new string('B', 100))
                        throw new InvalidOperationException("Expected all B characters to survive insertion.");
                    searchClock.Advance(100);
                    await DrainSearchColorsAsync();
                    CheckHighlightedCells(last, yellow, [(299, 0)]);
                    if (!CappedCount() || !DrawsBackground(first, yellow, 0, 1, 99))
                        throw new InvalidOperationException("Insertion did not displace just the clipped B.");
                    Display("\u001b[P");
                    searchClock.Advance(100);
                    await DrainSearchColorsAsync();
                    CheckHighlightedCells(last, yellow, []);
                    if (!CappedCount() || !DrawsBackground(first, yellow, 0, 0, 100))
                        throw new InvalidOperationException("Deletion did not restore all 100 earlier matches.");

                    // Reposition just one mark without changing the text
                    // of any matching line. Edit a different line in the
                    // same pane and frame, including during the first scan.
                    string prefix = "\u001b[H\u001b[2K" + new string('B', 98) + "e";
                    foreach (bool duringSearch in new[] { false, true })
                    {
                        query.Clear();
                        Display(prefix + "\u0301B\r\n\u001b[2KX\r\n\u001b[2KB\r\n" +
                            string.Concat(Enumerable.Repeat(new string('B', 100) + "\r\n", 99)));
                        var original = first.Snapshot!;
                        if (duringSearch)
                            await WithSearchWorkersHeldAsync(deadline.Token, () => query.Text = "B",
                                beforePublication: SeparateMark);
                        else
                        {
                            query.Text = "B";
                            await Until(CappedCount);
                            await DrainSearchColorsAsync();
                            CheckHighlightedCells(last, yellow, []);
                            SeparateMark();
                        }
                        searchClock.Advance(100);
                        await DrainSearchColorsAsync();
                        CheckHighlightedCells(last, yellow, [(299, 0)]);

                        void SeparateMark()
                        {
                            Display(prefix + "\u001b[100G\u0301B\r\nY");
                            var current = first.Snapshot!;
                            if (current[0] != original[0] || current[1] != "Y" ||
                                original.ColumnRange(0, 100, 101).Start != 99 ||
                                current.ColumnRange(0, 100, 101).Start != 100)
                                throw new InvalidOperationException("Expected only the layout of the first line and text of the second to change.");
                        }
                    }
                    Click(close);
                }
                finally
                {
                    first.Scroller.Width = double.NaN;
                    host.Width = 640;
                    host.Height = 350;
                    tab.Zoom(0);
                    host.UpdateLayout();
                    terminal.ReleaseNativeState();
                }

                void Display(string text)
                {
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(text));
                    render.Invoke(tab, [terminal.GetRows()]);
                    host.UpdateLayout();
                }
            }

            async Task CheckCappedSearchCombiningMarkAsync(bool duringSearch)
            {
                var terminal = new TerminalOutput(columns: duringSearch ? 1024 : 120, retainedRowLimit: 200, screenRows: 24);
                try
                {
                    string hidden = new string(' ', 100) + new string('B', 920) + "\r\n";
                    Display(duringSearch ? string.Concat(Enumerable.Repeat("gap\r\n", 11)) +
                        string.Concat(Enumerable.Repeat(hidden, 11)) + "gap\r\nX" :
                        string.Concat(Enumerable.Repeat(new string('B', 100) + "\r\n", 100)) +
                        string.Concat(Enumerable.Repeat("gap\r\n", 24)) + "X");
                    query.Clear();
                    tab.ShowSearch();
                    foreach (var surface in panes) surface.ScrollToEnd();
                    host.UpdateLayout();
                    var pane = panes.MaxBy(p => p.VisibleColumns().End)!;
                    int edge = pane.VisibleColumns().End;
                    int target = pane.Snapshot!.Count - 1;
                    string prefix = "\r\u001b[2K" + new string('a', edge - 2) + "e";
                    // CHA separates the combining accent from e. The B is
                    // one cell to the right of the widest visible range.
                    string separate = $"\u001b[{edge}G";
                    string upper = "\u001b[23;1H" + prefix;
                    Display(upper + separate + "\u0301C\u001b[24;1H" + prefix + separate + "\u0301B");
                    var before = pane.Snapshot!;
                    if (edge >= before.Columns || before.ColumnRange(target, edge, edge + 1).Start != edge ||
                        (duringSearch ? pane.VisibleRows().First > 11 : panes.Any(p => p.VisibleRows().First < 100)))
                        throw new InvalidOperationException($"Expected the isolated accent at cell {edge}, got B at {before.ColumnRange(target, edge, edge + 1)} in rows {pane.VisibleRows()}.");
                    if (duringSearch)
                        await WithSearchWorkersHeldAsync(deadline.Token, () => query.Text = "B", beforePublication: JoinAccent);
                    else
                    {
                        query.Text = "B";
                        await Until(CappedCount);
                        JoinAccent();
                        if (!CappedCount()) throw new InvalidOperationException("Joining the accent lost the count.");
                    }
                    await ExpectYellowAsync(pane, target, edge - 1, duringSearch ? null : ToggleUpperAccent);
                    Click(close);

                    void ToggleUpperAccent(int step)
                    {
                        Display(upper + (step % 2 == 0 ? "" : separate) + "\u0301C");
                        var current = pane.Snapshot!;
                        if (current[target - 1] != before[target - 1] || current[target] != before[target] ||
                            current.ColumnRange(target - 1, edge, edge + 1).Start != (step % 2 == 0 ? edge - 1 : edge) ||
                            current.ColumnRange(target, edge, edge + 1).Start != edge - 1 || !CappedCount())
                            throw new InvalidOperationException("Expected only C to move while B and the count stayed put.");
                    }

                    void JoinAccent()
                    {
                        Display(prefix + "\u0301B");
                        var after = pane.Snapshot!;
                        if (before[target] != after[target] || after.ColumnRange(target, edge, edge + 1).Start != edge - 1 ||
                            pane.VisibleColumns().End != edge)
                            throw new InvalidOperationException("Expected the same text with B in the last visible cell.");
                    }
                }
                finally { terminal.ReleaseNativeState(); }

                void Display(string text)
                {
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(text));
                    render.Invoke(tab, [terminal.GetRows()]);
                    host.UpdateLayout();
                }
            }

            async Task CheckCappedSearchReflowAsync(bool duringSearch)
            {
                const int target = 260;
                var terminal = new TerminalOutput(columns: 80, retainedRowLimit: 500, screenRows: 24);
                var pane = panes[0];
                try
                {
                    tab.Zoom(-16);
                    host.Width = 920;
                    string text = string.Concat(Enumerable.Repeat(new string('B', 50) + "\r\n", 200)) +
                        string.Concat(Enumerable.Repeat("gap\r\n", target - 200)) +
                        new string('A', 80) + "BZ" + string.Concat(Enumerable.Repeat("\r\ntail", 60));
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(text));
                    render.Invoke(tab, [terminal.GetRows()]);
                    query.Clear();
                    tab.ShowSearch();
                    pane.ScrollToRow(200);
                    panes[1].ScrollToEnd();
                    host.UpdateLayout();
                    var (first, end) = pane.VisibleRows();
                    pane.ScrollToRow(target + 1 - (end - first));
                    host.UpdateLayout();
                    var rows = pane.VisibleRows();
                    if (rows.First < 200 || rows.End != target + 1 || panes[1].VisibleRows().First <= target + 1 ||
                        pane.Snapshot![target + 1] != "BZ" || pane.VisibleColumns().End <= 80)
                        throw new InvalidOperationException($"Expected the wrapped B just below {rows}, columns {pane.VisibleColumns()}.");
                    if (duringSearch)
                        await WithSearchWorkersHeldAsync(deadline.Token, () => query.Text = "B", beforePublication: Resize);
                    else
                    {
                        query.Text = "B";
                        await Until(CappedCount);
                        Resize();
                        if (!CappedCount()) throw new InvalidOperationException("Reflow lost the confirmed count.");
                    }
                    await ExpectYellowAsync(pane, target, 80, duringSearch ? null : ScrollOtherPane);
                    CheckHighlightedCells(pane, Color.FromRgb(255, 213, 79), [(target, 80)]);
                    Click(close);

                    void ScrollOtherPane(int step)
                    {
                        int top = target + 3 + step % 2;
                        panes[1].ScrollToRow(top);
                        host.UpdateLayout();
                        if (panes[1].VisibleRows().First != top || pane.VisibleRows() != rows || !CappedCount())
                            throw new InvalidOperationException("Expected only the pane below B to scroll.");
                    }

                    void Resize()
                    {
                        terminal.Resize(81, 24);
                        render.Invoke(tab, [terminal.GetRows()]);
                        host.UpdateLayout();
                        if (pane.VisibleRows() != rows || pane.Snapshot![target][80] != 'B' || pane.Snapshot[target + 1] != "Z")
                            throw new InvalidOperationException("Expected only B to enter the same visible rows.");
                    }
                }
                finally
                {
                    host.Width = 640;
                    tab.Zoom(0);
                    host.UpdateLayout();
                    terminal.ReleaseNativeState();
                }
            }

            async Task CheckCappedSearchColumnsAsync()
            {
                var terminal = new TerminalOutput(columns: 768, retainedRowLimit: 100, screenRows: 60);
                try
                {
                    tab.Zoom(-16);
                    string hidden = new string(' ', 230) + new string('B', 500) + "\r\n";
                    string line = new string('X', 768);
                    string text = string.Concat(Enumerable.Repeat(hidden, 20)) + "B" + new string(' ', 119) + "B\r\n" +
                        line + "\uFEFFY\u001b[60;1HZ";
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(text));
                    render.Invoke(tab, [terminal.GetRows()]);
                    query.Clear();
                    tab.ShowSearch();
                    foreach (var surface in panes) surface.ScrollToRow(0);
                    host.UpdateLayout();
                    if (panes.Any(p => p.VisibleRows().First != 0 || p.VisibleRows().End <= 20 ||
                        p.VisibleColumns().First != 0 || p.VisibleColumns().End > 120))
                        throw new InvalidOperationException("Expected all rows and only the last row's first B in view.");
                    query.Text = "B";
                    await ExpectYellowAsync(panes[1], 20, 0);
                    // A subsequent prefetch sees only rows without hits.
                    // It must not forget that the earlier pass was capped.
                    await DrainSearchColorsAsync();
                    double width = (panes[0].DesiredSize.Width - 8) / panes[0].Snapshot!.Columns;
                    panes[0].Scroller.ScrollToHorizontalOffset(110 * width);
                    host.UpdateLayout();
                    if (panes[0].VisibleColumns() is not (110, > 120 and <= 230))
                        throw new InvalidOperationException($"Expected to reveal just the right B, got {panes[0].VisibleColumns()}.");
                    await ExpectYellowAsync(panes[0], 20, 120, MoveWrapMark);
                    await ExpectYellowAsync(panes[1], 20, 0);
                    Click(close);

                    void MoveWrapMark(int step)
                    {
                        string rewrite = "\u001b[22;1H\u001b[J" + line +
                            (step % 2 == 0 ? "Y\u001b[23;1H\uFEFF" : "\uFEFFY") + "\u001b[60;1HZ";
                        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(rewrite));
                        var current = terminal.GetRows();
                        render.Invoke(tab, [current]);
                        if (current[21] + current[22] != line + "\uFEFFY" || !current.IsSoftWrapped(21) ||
                            current[22].Length != (step % 2 == 0 ? 2 : 1) || !CappedCount())
                            throw new InvalidOperationException($"Expected only the position of the wrap mark to change, step {step}, lengths {current[21].Length}/{current[22].Length}, wrapped {current.IsSoftWrapped(21)}, count {searchStatus!.Text}.");
                    }
                }
                finally
                {
                    panes[0].Scroller.ScrollToHorizontalOffset(0);
                    tab.Zoom(0);
                    host.UpdateLayout();
                    terminal.ReleaseNativeState();
                }
            }

            bool CappedCount() => ShowsSearchCount(TerminalSearch.Limit.ToString("N0") + "+");

            async Task DrainSearchColorsAsync()
            {
                // The visible pass and the count finish independently.
                // Also allow a prefetch pass to follow the visible pass.
                for (int pass = 0; pass < 2; pass++)
                {
                    await WithSearchWorkersHeldAsync(deadline.Token, () => { });
                    await tab.UpdateSearchIfDueAsync();
                }
                await WithSearchWorkersHeldAsync(deadline.Token, () => { });
            }

            async Task WaitForSharedSearchAsync(string count)
            {
                await Until(() => ShowsSearchCount(count));
                await DrainSearchColorsAsync();
            }

            async Task ExpectYellowAsync(TerminalSurface pane, int row, int column, Action<int>? change = null)
            {
                bool IsYellow() => CappedCount() && DrawsYellow(pane, row, column);
                // No clock advance: horizontal movement and layout-only
                // rewrites must not introduce a new idle delay.
                await tab.UpdateSearchIfDueAsync();
                for (int attempt = 0; !IsYellow(); attempt++)
                {
                    if (attempt == 100)
                        throw new InvalidOperationException($"Missing visible B at ({row}, {column}) with count {searchStatus!.Text}.");
                    await Task.Delay(10, deadline.Token);
                }
                for (int step = 0; change is not null && step < 5; step++)
                {
                    change(step);
                    searchClock.Advance(33);
                    await tab.UpdateSearchIfDueAsync();
                    if (!IsYellow()) throw new InvalidOperationException("Movement displaced a valid visible hit.");
                }

            }

            static bool DrawsYellow(TerminalSurface pane, int row, int column)
            {
                pane.UpdateLayout();
                return DrawsBackground(pane, Color.FromRgb(255, 213, 79), row, column, 1);
            }

            async Task CheckPendingSearchCountAsync()
            {
                var terminal = new TerminalOutput(columns: 8, retainedRowLimit: 100, screenRows: 8);
                try
                {
                    Display("A");
                    tab.ShowSearch();
                    query.Text = "B";
                    await Until(() => ShowsSearchCount(App.Text("NoSearchMatch")));
                    Display("\r\u001b[2KA");
                    if (!ShowsSearchCount(App.Text("NoSearchMatch")))
                        throw new InvalidOperationException("An identical rewrite invalidated a count of zero.");
                    for (int i = 0; i < 3; i++)
                    {
                        if (i > 0)
                        {
                            searchClock.Advance(50);
                            await tab.UpdateSearchIfDueAsync();
                        }
                        Display("\r\nB");
                        ExpectSearching();
                    }
                    searchClock.Advance(99);
                    await tab.UpdateSearchIfDueAsync();
                    ExpectSearching();
                    searchClock.Advance(1);
                    await tab.UpdateSearchIfDueAsync();
                    if (!ShowsSearchCount("3")) throw new InvalidOperationException("Text edits did not restart the recount delay.");
                    Display("\r\u001b[2KB");
                    if (!ShowsSearchCount("3"))
                        throw new InvalidOperationException("An identical rewrite invalidated a confirmed count.");
                    Display("\r\nB");
                    ExpectSearching();
                    await Until(() => ShowsSearchCount("4"));
                    query.Clear();
                    Display("B");
                    if (!ShowsSearchCount("")) throw new InvalidOperationException("An empty search acquired a pending count.");
                    Click(close);
                }
                finally { terminal.ReleaseNativeState(); }

                void Display(string text)
                {
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(text));
                    render.Invoke(tab, [terminal.GetRows()]);
                }

                void ExpectSearching()
                {
                    if (!ShowsSearchCount(App.Text("Searching")))
                        throw new InvalidOperationException($"Expected a pending count before the delayed recount, got '{searchStatus!.Text}'.");
                }
            }

            void PrepareSearch(TerminalOutput newer, int count)
            {
                string hidden = count == 5001
                    ? string.Join("\r\n", Enumerable.Repeat(new string('X', 100), 50))
                    : string.Join("\r\n", Enumerable.Repeat(new string('X', 303), 33));
                newer.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(hidden + "\u001b[100;1HX"));
                render.Invoke(tab, [newer.GetRows()]);
                foreach (var pane in panes)
                {
                    pane.ScrollToEnd();
                    pane.Scroller.ScrollToHorizontalOffset(0);
                }
                host.UpdateLayout();
                query.Clear();
                tab.ShowSearch();
            }

            async Task CheckSearchResultsAsync(int count)
            {
                query.Text = "X";
                await Until(() => !ShowsSearchCount(App.Text("Searching")));
                if (!ShowsSearchCount(count.ToString("N0")))
                    throw new InvalidOperationException($"Prefetch blocked search aggregation for {count} matches.");
                await Until(() => panes.All(pane => DrawsYellow(pane, 99, 0)));
                foreach (var pane in panes) CheckHighlightedCells(pane, Color.FromRgb(255, 213, 79), [(99, 0)]);
            }

            async Task CheckSearchDuringPrefetchAsync()
            {
                var history = new TerminalSurface();
                var state = new TerminalHighlightState();
                using var resume = new ManualResetEventSlim();
                var started = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
                var highlights = new TerminalHighlightView(history.Dispatcher, state)
                {
                    PrefetchStarted = (_, _) =>
                    {
                        started.TrySetResult();
                        if (!resume.Wait(TimeSpan.FromSeconds(5))) throw new TimeoutException("Search did not complete.");
                    }
                };
                var window = new Window { Content = history.Scroller, Width = 580, Height = 320, ShowActivated = false, ShowInTaskbar = false };
                var older = new TerminalOutput(columns: 80, retainedRowLimit: 100, screenRows: 100);
                var newer = new TerminalOutput(columns: 320, retainedRowLimit: 100, screenRows: 100);
                try
                {
                    window.Show();
                    highlights.Attach(history);
                    DisplayHighlightText("history\u001b[100;1HA", older, highlights, window, history);
                    PrepareSearch(newer, 10000);
                    state.SetRules(new HighlightSet(Guid.NewGuid(), "Busy", true,
                        [new TerminalHighlightRule(Guid.NewGuid(), "A", "A", true, false, new(null, 0x00FF00, null, null))]));
                    await highlights.UpdateAsync();
                    var quota = ApplicationResources.SearchCache;
                    using var held = quota.Reserve(quota.Available - 2_400_000);
                    var prefetch = highlights.UpdateAsync();
                    try
                    {
                        await started.Task.WaitAsync(deadline.Token);
                        await CheckSearchResultsAsync(10000);
                        CheckHighlightedCells(history, Colors.Lime, [(99, 0)]);
                    }
                    finally
                    {
                        resume.Set();
                        await prefetch;
                    }
                    foreach (var pane in panes) CheckHighlightedCells(pane, Color.FromRgb(255, 213, 79), [(99, 0)]);
                    Click(close);
                }
                finally
                {
                    highlights.Detach();
                    window.Close();
                    older.ReleaseNativeState();
                    newer.ReleaseNativeState();
                }
            }

            async Task CheckSearchMemoryRecoveryAsync()
            {
                var output = new TerminalOutput(columns: 1024, retainedRowLimit: 100, screenRows: 10);
                var quota = ApplicationResources.SearchCache;
                var yellow = Color.FromRgb(255, 213, 79);
                try
                {
                    string block = string.Join("\r\n", Enumerable.Repeat(new string('B', 1000), 10));
                    output.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(block));
                    render.Invoke(tab, [output.GetRows()]);
                    query.Clear();
                    tab.ShowSearch();
                    host.UpdateLayout();
                    long baseline = quota.Used;
                    using (var held = quota.Reserve(quota.Available - 512 * 1024))
                    {
                        query.Text = "B";
                        await WaitForSharedSearchAsync(TerminalSearch.Limit.ToString("N0"));
                        // Initially even the scan cannot fit. Then it fits,
                        // but retaining all 10,000 hits still cannot.
                        foreach (long available in new long[] { 512 * 1024, 512 * 1024, 1_100_000 })
                        {
                            held.Resize(held.Size + quota.Available - available);
                            searchClock.Advance(500);
                            await DrainSearchColorsAsync();
                            if (quota.Used != baseline + held.Size)
                                throw new InvalidOperationException("Deferred search retained its working memory.");
                            CheckHighlightedCells(panes[0], yellow, []);
                        }
                    }
                    searchClock.Advance(500);
                    await DrainSearchColorsAsync();
                    host.UpdateLayout();
                    foreach (var pane in panes)
                        if (!DrawsBackground(pane, yellow, 0, 0, 1000))
                            throw new InvalidOperationException($"Search did not recover after cache pressure ended. Rows {pane.VisibleRows()}, bytes {quota.Used - baseline}.");
                    Click(close);
                }
                finally { output.ReleaseNativeState(); }
            }

            async Task CheckSearchOverPrefetchAsync(long available, int count)
            {
                var rules = new HighlightSet(Guid.NewGuid(), "Prefetched", true,
                    [new TerminalHighlightRule(Guid.NewGuid(), "A", "A", true, false, new(null, 0x00FF00, null, null))]);
                var other = new TerminalTab("prefetch-fixture.ttty", null, fixtureHighlights: rules);
                var window = new Window { Content = other, Width = 580, Height = 320, ShowActivated = false, ShowInTaskbar = false };
                var older = new TerminalOutput(columns: 160, retainedRowLimit: 100, screenRows: 100);
                var newer = new TerminalOutput(columns: 320, retainedRowLimit: 100, screenRows: 100);
                var quota = ApplicationResources.SearchCache;
                long baseline = quota.Used;
                try
                {
                    window.Show();
                    window.UpdateLayout();
                    var history = FindControls<TerminalSurface>(other).Single();
                    older.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(
                        string.Join("\r\n", Enumerable.Repeat(new string('A', 128), 75)) + "\u001b[100;1HA"));
                    render.Invoke(other, [older.GetRows()]);
                    window.UpdateLayout();
                    await Until(() => other.CaptureAiHighlightRow(1) is { Spans.Length: 128 });
                    CheckHighlightedCells(history, Colors.Lime, [(99, 0)]);

                    PrepareSearch(newer, count);
                    using var held = quota.Reserve(quota.Available - available);
                    await CheckSearchResultsAsync(count);
                    CheckHighlightedCells(history, Colors.Lime, [(99, 0)]);
                    Click(close);
                }
                finally
                {
                    await other.ReleaseRemovedOutputAsync();
                    window.Close();
                    older.ReleaseNativeState();
                    newer.ReleaseNativeState();
                }
                if (quota.Used > baseline)
                    throw new InvalidOperationException("Closing search and its competing tab retained cache memory.");
            }

            async Task CheckSearchMoveDuringReflowAsync(bool backwards)
            {
                var terminal = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 3);
                var pane = panes[0];
                var yellow = Color.FromRgb(255, 213, 79);
                try
                {
                    // Keep the split pane above its minimum height with only
                    // two complete terminal rows visible.
                    tab.Zoom(27);
                    terminal.Receive(TerminalReceiveSource.Data, "BXYZB"u8);
                    render.Invoke(tab, [terminal.GetRows()]);
                    pane.Focus();
                    tab.ShowSearch();
                    query.Text = "B";
                    await WaitForSharedSearchAsync("2");
                    host.UpdateLayout();
                    double rowHeight = pane.DesiredSize.Height / 2;
                    pane.Scroller.Height = 2.25 * rowHeight + pane.Scroller.ActualHeight - pane.ViewportHeight;
                    pane.ScrollToEnd();
                    host.UpdateLayout();
                    Click(next);
                    await Until(() => CurrentRow(pane) == 0);
                    if (pane.PageRowCount != 2 || pane.VisibleRows() != (0, 2))
                        throw new InvalidOperationException($"Expected two rows, got {pane.PageRowCount} in {pane.ViewportHeight}px at {rowHeight}px per row.");
                    CheckHighlightedCells(pane, yellow, [(0, 0), (1, 0)], outlined: (0, 0));
                    await WithSearchWorkersHeldAsync(deadline.Token, () =>
                    {
                        Click(backwards ? previous : next);
                        terminal.Receive(TerminalReceiveSource.Data, "\u001b[H\u001b[2JBXYZB"u8);
                        terminal.Resize(2, 3);
                        var narrow = terminal.GetRows();
                        if (narrow is not ["BX", "YZ", "B"])
                            throw new InvalidOperationException($"Unexpected reflow: {string.Join("|", narrow)}.");
                        render.Invoke(tab, [narrow]);
                        if (CurrentRow(pane) is not null)
                            throw new InvalidOperationException("The original B kept its outline after erasure.");
                    });
                    await Until(() => CurrentRow(pane) is not null);
                    host.UpdateLayout();
                    if (CurrentRow(pane) != 2 || pane.VisibleRows() != (1, 3))
                        throw new InvalidOperationException($"Expected the last B on YZ/B, selected row {CurrentRow(pane)}, viewport {pane.VisibleRows()}.");
                    CheckHighlightedCells(pane, yellow, [(2, 0)], outlined: (2, 0));
                    Click(close);
                }
                finally
                {
                    pane.Scroller.ClearValue(FrameworkElement.HeightProperty);
                    tab.Zoom(0);
                    host.UpdateLayout();
                    terminal.ReleaseNativeState();
                }
            }

            async Task CheckHistorySearchDuringReflowAsync()
            {
                var terminal = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 80);
                var pane = panes[0];
                var yellow = Color.FromRgb(255, 213, 79);
                try
                {
                    terminal.Receive(TerminalReceiveSource.Data, "BBBB\r\nA\r\nB\u001b[60;1HZ"u8);
                    render.Invoke(tab, [terminal.GetRows()]);
                    pane.Focus();
                    tab.ShowSearch();
                    query.Text = "B";
                    await WaitForSharedSearchAsync("5");
                    pane.ScrollToRow(1);
                    host.UpdateLayout();
                    Click(next);
                    await Until(() => CurrentRow(pane) == 2);
                    CheckHighlightedCells(pane, yellow, [(2, 0)], outlined: (2, 0));
                    // The hidden BBBB takes an extra row. The pane must
                    // stay anchored at A when it retries the pending move.
                    await WithSearchWorkersHeldAsync(deadline.Token, () =>
                    {
                        Click(next);
                        terminal.Receive(TerminalReceiveSource.Data, "\u001b[3;1H\u001b[2KB"u8);
                        terminal.Resize(2, 80);
                        render.Invoke(tab, [terminal.GetRows()]);
                        if (CurrentRow(pane) is not null)
                            throw new InvalidOperationException("Expected to lose the outline below the history anchor.");
                    });
                    await Until(() => CurrentRow(pane) is not null);
                    host.UpdateLayout();
                    if (CurrentRow(pane) != 3 || pane.VisibleRows().First != 2 || pane.Snapshot![2] != "A")
                        throw new InvalidOperationException($"Search left its history anchor: row {CurrentRow(pane)}, viewport {pane.VisibleRows()}.");
                    CheckHighlightedCells(pane, yellow, [(3, 0)], outlined: (3, 0));
                    Click(close);
                }
                finally { terminal.ReleaseNativeState(); }
            }

            async Task CheckSearchMoveAfterOutlineLossAsync(bool moveMark)
            {
                var terminal = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 3);
                var yellow = Color.FromRgb(255, 213, 79);
                try
                {
                    Show(false);
                    panes[0].Focus();
                    tab.ShowSearch();
                    query.Text = "B";
                    await WaitForSharedSearchAsync("2");
                    foreach (bool backwards in new[] { false, true })
                    {
                        var button = backwards ? previous : next;
                        var edge = backwards ? (Row: 1, Column: 0) : (Row: 0, Column: 2);
                        Click(button);
                        await Until(() => CurrentRow(panes[0]) == edge.Row);
                        CheckHighlightedCells(panes[0], yellow, [(0, 2), (1, 0)], edge);
                        // Lose the outline either while queued or after the
                        // worker has received the original search anchor.
                        await WithSearchWorkersHeldAsync(deadline.Token, () =>
                        {
                            Click(button);
                            if (!backwards) EraseAnchor();
                        }, beforePublication: backwards ? EraseAnchor : null);

                        void EraseAnchor()
                        {
                            Show(!backwards);
                            if (CurrentRow(panes[0]) is not null)
                                throw new InvalidOperationException("Erasing the search anchor did not clear its outline.");
                        }
                        await Until(() => CurrentRow(panes[0]) is not null);
                        CheckHighlightedCells(panes[0], yellow, [(0, 2), (1, 0)], edge);
                        CheckHighlightedCells(panes[1], yellow, [(0, 2), (1, 0)]);
                    }
                    Click(close);
                }
                finally { terminal.ReleaseNativeState(); }

                void Show(bool trailing)
                {
                    terminal.Receive(TerminalReceiveSource.Data, !moveMark ? "\u001b[H\u001b[2JXYBAB"u8 :
                        trailing ? "\u001b[H\u001b[2JXYBA\uFEFFB"u8 : "\u001b[H\u001b[2JXYBAB\u001b[2;1H\uFEFF"u8);
                    render.Invoke(tab, [terminal.GetRows()]);
                }
            }

            async Task CheckSearchAcrossMarkBoundaryAsync()
            {
                var terminal = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 3);
                try
                {
                    render.Invoke(tab, [WriteWrapMark(terminal, trailing: false, initial: true)]);
                    panes[0].Focus();
                    tab.ShowSearch();
                    query.Text = "B";
                    Click(next);
                    await Until(() => ShowsSearchCount("1") && CurrentRow(panes[0]) == 1);
                    await DrainSearchColorsAsync();
                    var yellow = Color.FromRgb(255, 213, 79);
                    CheckHighlightedCells(panes[0], yellow, [(1, 0)], outlined: (1, 0));
                    foreach (bool trailing in new[] { true, false })
                    {
                        render.Invoke(tab, [WriteWrapMark(terminal, trailing)]);
                        // Refresh the label synchronously to distinguish a
                        // retained count from stale text awaiting a recount.
                        tab.UpdateLabels();
                        if (!ShowsSearchCount("1") || panes.Any(pane => CurrentRow(pane) is not null))
                            throw new InvalidOperationException("Moving a wrap mark lost the count or retained the erased B.");
                        foreach (var pane in panes) CheckHighlightedCells(pane, yellow, [(1, 0)]);
                    }
                    Click(close);
                }
                finally { terminal.ReleaseNativeState(); }
            }

            async Task CheckReflowedSearchRewriteAsync(int width)
            {
                var terminal = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 3);
                try
                {
                    terminal.Receive(TerminalReceiveSource.Data, "ABCDB"u8);
                    render.Invoke(tab, [terminal.GetRows()]);
                    panes[0].Focus();
                    tab.ShowSearch();
                    query.Text = "B";
                    Click(next);
                    Click(next);
                    await Until(() => ShowsSearchCount("2") && CurrentRow(panes[0]) == 1);
                    await DrainSearchColorsAsync();
                    var yellow = Color.FromRgb(255, 213, 79);
                    CheckHighlightedCells(panes[0], yellow, [(0, 1), (1, 0)], outlined: (1, 0));
                    panes[1].Focus();
                    Click(next);
                    await Until(() => CurrentRow(panes[1]) == 0);
                    var rewritten = RewriteAcrossWidths(terminal, width);
                    render.Invoke(tab, [rewritten]);
                    if (!ShowsSearchCount("2") || CurrentRow(panes[0]) is not null || CurrentRow(panes[1]) != 0)
                        throw new InvalidOperationException("Reflow lost the count or failed to distinguish retained and replaced input.");
                    (int, int)[] cells = width switch { 5 => [(0, 1), (0, 4)], 4 => [(0, 1), (1, 0)], 3 => [(0, 1), (1, 1)],
                        _ => throw new ArgumentOutOfRangeException(nameof(width)) };
                    CheckHighlightedCells(panes[0], yellow, cells);
                    CheckHighlightedCells(panes[1], yellow, cells, outlined: (0, 1));
                    if (width == 5)
                    {
                        // Complete a pending query after its single-row match
                        // has wrapped onto two rows in the published frame.
                        await WithSearchWorkersHeldAsync(deadline.Token, () => query.Text = "DB",
                            beforePublication: () => render.Invoke(tab, [RewriteAcrossWidths(terminal, 4)]));
                        await WaitForSharedSearchAsync("1");
                        foreach (var pane in panes) CheckHighlightedCells(pane, yellow, [(0, 3), (1, 0)]);
                        // A different line now needs recounting. Its update
                        // must not hide the unchanged match during that work.
                        RewriteAcrossWidths(terminal, 5);
                        terminal.Receive(TerminalReceiveSource.Data, "\u001b[2;1HDB"u8);
                        render.Invoke(tab, [terminal.GetRows()]);
                        foreach (var pane in panes) CheckHighlightedCells(pane, yellow, [(0, 3)], span: 2);
                        await WaitForSharedSearchAsync("2");
                        foreach (var pane in panes) CheckHighlightedCells(pane, yellow, [(0, 3), (1, 0)], span: 2);
                    }
                    Click(close);
                }
                finally { terminal.ReleaseNativeState(); }
            }

            async Task CheckSearchAfterIdenticalRewriteAsync()
            {
                var terminal = new TerminalOutput(columns: 8, retainedRowLimit: 100, screenRows: 3);
                try
                {
                    terminal.Receive(TerminalReceiveSource.Data, "A\uFEFFBC"u8);
                    render.Invoke(tab, [terminal.GetRows()]);
                    foreach (var pane in panes) pane.Scroller.ScrollToHorizontalOffset(0);
                    tab.ShowSearch();
                    query.Text = "B";
                    await WaitForSharedSearchAsync("1");
                    CheckSharedHighlight();
                    Action[] rewrites = [() => Rewrite(), () => Rewrite(blue: true), () => Rewrite(shrink: true)];
                    foreach (var rewrite in rewrites)
                    {
                        rewrite();
                        CheckSharedHighlight();
                    }
                    Click(close);
                    await CheckRuleRewritesAsync(panes, rewrites, deadline.Token);
                    await CheckCurrentMatchAfterRewriteAsync(terminal);

                    void Rewrite(bool blue = false, bool shrink = false)
                    {
                        terminal.Receive(TerminalReceiveSource.Data, blue
                            ? "\r\u001b[2KA\uFEFFBC\u001b[44m\u001b[J\u001b[0m"u8 : "\r\u001b[2KA\uFEFFBC"u8);
                        if (shrink)
                        {
                            // Drop the two display-only rows before publishing the next snapshot.
                            terminal.Resize(8, 1);
                            terminal.Resize(8, 3);
                        }
                        var snapshot = terminal.GetRows();
                        if (snapshot.Count != (blue ? 3 : 1) || snapshot.TextRowCount != 1 || snapshot[0] != "A\uFEFFBC")
                            throw new InvalidOperationException($"Expected one text row and {(blue ? 2 : 0)} display-only rows, " +
                                $"got {snapshot.TextRowCount} text rows out of {snapshot.Count}.");
                        render.Invoke(tab, [snapshot]);
                    }

                    void CheckSharedHighlight()
                    {
                        if (!ShowsSearchCount("1") || panes.Any(pane => CurrentRow(pane) != null))
                            throw new InvalidOperationException("Expected one match without moving either pane to it.");
                        foreach (var pane in panes) CheckHighlightedCells(pane, Color.FromRgb(255, 213, 79), [(0, 1)]);
                    }
                }
                finally { terminal.ReleaseNativeState(); }
            }

            async Task CheckCurrentMatchAfterRewriteAsync(TerminalOutput terminal)
            {
                RewriteLine();
                panes[0].Focus();
                tab.ShowSearch();
                query.Text = "B";
                await WaitForSharedSearchAsync("2");
                Click(next);
                await Until(() => CurrentRow(panes[0]) == 0);
                CheckMatches(0, null);

                RewriteLine();
                CheckMatches(null, null);
                Click(next);
                await Until(() => CurrentRow(panes[0]) == 0);
                CheckMatches(0, null);

                panes[1].Focus();
                Click(previous);
                await Until(() => CurrentRow(panes[1]) == 0);
                CheckMatches(0, 3);
                // Redrawing the existing B retains its cell. Erasing it before retyping does not.
                terminal.Receive(TerminalReceiveSource.Data, "\u001b[4GB"u8);
                render.Invoke(tab, [terminal.GetRows()]);
                CheckMatches(0, 3);
                terminal.Receive(TerminalReceiveSource.Data, "\u001b[4G\u001b[XB"u8);
                render.Invoke(tab, [terminal.GetRows()]);
                CheckMatches(0, null);
                Click(close);

                void RewriteLine()
                {
                    terminal.Receive(TerminalReceiveSource.Data, "\r\u001b[2KB1 B2"u8);
                    render.Invoke(tab, [terminal.GetRows()]);
                }

                void CheckMatches(int? first, int? second)
                {
                    if (!ShowsSearchCount("2")) throw new InvalidOperationException("An identical rewrite changed the match count.");
                    var yellow = Color.FromRgb(255, 213, 79);
                    CheckHighlightedCells(panes[0], yellow, [(0, 0), (0, 3)], first is int a ? (0, a) : null);
                    CheckHighlightedCells(panes[1], yellow, [(0, 0), (0, 3)], second is int b ? (0, b) : null);
                }
            }

            async Task CheckSearchAfterReconnectAsync()
            {
                panes[0].Scroller.ScrollToTop();
                panes[1].ScrollToEnd();
                panes[1].Scroller.ScrollToHorizontalOffset(80);
                host.UpdateLayout();
                double horizontal = panes[1].Scroller.HorizontalOffset;
                if (horizontal == 0) throw new InvalidOperationException("The following pane must be scrolled horizontally.");
                panes[0].Focus();
                tab.ShowSearch();
                var matchCase = FindControls<CheckBox>(tab.TerminalArea)
                    .Single(option => Equals(option.Content, App.Text("MatchCase")));
                matchCase.IsChecked = true;
                query.Text = "match";
                Click(next);
                await Until(() => ShowsSearchCount("3") && CurrentRow(panes[0]) == 55 && panes[0].VisibleRows().First > 0);

                // Leave a navigation request queued until the new terminal is displayed.
                await WithSearchWorkersHeldAsync(deadline.Token, () =>
                {
                    Click(next);
                    WithTerminal(80, 24, replacement =>
                    {
                        var lines = Enumerable.Range(0, 100).Select(i => i is 55 or 59 ? "match" : i == 90 ? "Match" : "row");
                        replacement.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(string.Join("\r\n", lines)));
                        render.Invoke(tab, [replacement.GetRows()]);
                    });
                });

                await Until(() => ShowsSearchCount("2"));
                await host.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle);
                if (query.Text != "match" || matchCase.IsChecked != true)
                    throw new InvalidOperationException("Reconnect lost the query or case option.");
                if (panes.Any(p => CurrentRow(p) != null))
                    throw new InvalidOperationException("A match or pending search move survived reconnect.");
                if (panes[0].VisibleRows().First != 0 || panes[1].VisibleRows().End != 100 ||
                    panes[1].Scroller.HorizontalOffset != horizontal)
                    throw new InvalidOperationException("Reconnect misplaced the browsing or following pane.");
                Click(next);
                await Until(() => CurrentRow(panes[0]) == 55);
                Click(close);
            }

            var terminal = new TerminalOutput(columns: 80, retainedRowLimit: 100, screenRows: 24);
            try
            {
                host.Width = 560;
                string text = "aaaQ" + new string('a', 35) + "界" + new string('a', 9) + "Q" + new string('a', 24) + "Qaaaa";
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(text));
                var real = terminal.GetRows();
                render.Invoke(tab, [real]);
                // Finish WPF's focus scroll before positioning the pane for the first search.
                panes[0].Focus();
                await host.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle);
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
                while (!condition())
                {
                    await Task.Delay(10, deadline.Token);
                    searchClock.Advance(10);
                }
            }
        }
        finally
        {
            await tab.ReleaseRemovedOutputAsync();
            host.Close();
        }
    }

    private static async Task BeforeWorkerPublicationAsync(Dispatcher dispatcher, Func<Task> start, Action change)
    {
        using var continuation = new ManualResetEventSlim();
        void Posted(object? _, DispatcherHookEventArgs args)
        {
            if (args.Operation.Priority == DispatcherPriority.Normal && !dispatcher.CheckAccess()) continuation.Set();
        }
        dispatcher.Hooks.OperationPosted += Posted;
        try
        {
            var publication = start();
            if (publication.IsCompleted || !continuation.Wait(TimeSpan.FromSeconds(4)))
                throw new InvalidOperationException("The worker did not queue its result.");
            change();
            await publication.WaitAsync(TimeSpan.FromSeconds(4));
        }
        finally { dispatcher.Hooks.OperationPosted -= Posted; }
    }

    private static async Task WithSearchWorkersHeldAsync(CancellationToken token, Action whileHeld,
        Action? beforePublication = null)
    {
        var workers = TerminalHighlightView.Workers;
        int held = 0;
        try
        {
            for (; held < TerminalHighlightView.WorkerLimit; held++) await workers.WaitAsync(token);
            whileHeld();
            if (beforePublication is null) return;

            // Wait for a queued operation to take a slot, then act before yielding the dispatcher.
            do
            {
                await Task.Delay(15, token);
                workers.Release();
            } while (workers.Wait(0));
            held--;
            beforePublication();
            await workers.WaitAsync(token);
            held++;
        }
        finally { if (held > 0) workers.Release(held); }
    }

    private static async Task CheckRuleRewritesAsync(TerminalSurface[] panes, Action[] rewrites, CancellationToken token)
    {
        long baseline = ApplicationResources.SearchCache.Used;
        var rules = new TerminalHighlightState();
        var view = new TerminalHighlightView(panes[0].Dispatcher, rules);
        try
        {
            foreach (var pane in panes) view.Attach(pane);
            view.SetSnapshot(panes[0].Snapshot!);
            foreach (var rewrite in rewrites)
            {
                var set = new HighlightSet(Guid.NewGuid(), "Rewrite", true,
                    [new TerminalHighlightRule(Guid.NewGuid(), "B", "B", true, false, new(null, 0x00FF00, null, null))]);
                await WithSearchWorkersHeldAsync(token, () => rules.SetRules(set), beforePublication: () => Show(rewrite));
                CheckHighlight();
            }
            // Repeat with a completed rule. An added row needs its own evaluation.
            foreach (var rewrite in rewrites)
            {
                Show(rewrite);
                CheckHighlight();
                if (view.CaptureAiRow(3) is not null)
                    throw new InvalidOperationException("The removed or newly painted third row retained a stale highlight.");
                if (panes[0].Snapshot!.Count == 3)
                    while (view.CaptureAiRow(3) is not { Spans.Length: 0 }) await Task.Delay(15, token);
            }
        }
        finally { view.Detach(); }
        if (ApplicationResources.SearchCache.Used > baseline)
            throw new InvalidOperationException("Rewritten rows retained highlight memory after detach.");

        void Show(Action rewrite)
        {
            rewrite();
            view.SetSnapshot(panes[0].Snapshot!);
        }

        void CheckHighlight()
        {
            if (view.CaptureAiRow(1) is not { } row || (row.Id, row.Revision) != panes[0].Snapshot!.DisplayIdentity(0) ||
                row.Spans.Span is not [{ Start: 2, End: 3 }])
                throw new InvalidOperationException("The rule lost B at UTF-16 offset 2 after an identical rewrite.");
            foreach (var pane in panes) CheckHighlightedCells(pane, Colors.Lime, [(0, 1)]);
        }
    }

    private static void CheckHighlightedCells(TerminalSurface pane, Color expected, (int Row, int Column)[] cells,
        (int Row, int Column)? outlined = null, int span = 1)
    {
        pane.UpdateLayout();
        var (first, end) = pane.VisibleRows();
        var layer = DrawnRowLayer(pane);
        if (layer is null || layer.Children.Count != end - first || !pane.IsCurrentSnapshotRendered)
            throw new InvalidOperationException("Expected the visible rows of the current snapshot to be drawn.");
        // Row drawings use local coordinates. Include the offset of the WPF
        // visual so that moving a valid rectangle to a different row fails.
        var backgrounds = new List<Rect>();
        var outlines = new List<Rect>();
        foreach (DrawingVisual row in layer.Children)
            foreach (var item in Drawings<GeometryDrawing>(row.Drawing))
            {
                var bounds = Rect.Offset(item.Geometry.Bounds, row.Offset);
                if (item.Brush is SolidColorBrush brush && brush.Color == expected) backgrounds.Add(bounds);
                if (item.Pen?.Brush is SolidColorBrush pen && pen.Color == Colors.White) outlines.Add(bounds);
            }
        Check(backgrounds, cells, span, $"background {expected}");
        Check(outlines, outlined is { } current ? [current] : [], 1, "white outline");

        void Check(List<Rect> actual, (int Row, int Column)[] positions, int length, string kind)
        {
            foreach (var (row, column) in positions)
            {
                int index = actual.FindIndex(rect => CoversCells(pane, rect, row, column, length));
                if (index < 0)
                    throw new InvalidOperationException($"Missing {kind} at ({row}, {column}), width {length}. Drawn: {string.Join(", ", actual)}");
                actual.RemoveAt(index);
            }
            if (actual.Count != 0) throw new InvalidOperationException($"Unexpected {kind}: {string.Join(", ", actual)}");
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

    private static (HistoryClock Clock, TerminalHighlightState State, List<string> Evaluated, TerminalHighlightView View)
        TimedHighlights(Dispatcher dispatcher)
    {
        var clock = new HistoryClock();
        var state = new TerminalHighlightState();
        var evaluated = new List<string>();
        var view = new TerminalHighlightView(dispatcher, state, clock)
        {
            EvaluationStarted = (snapshot, row) => evaluated.Add(snapshot[row])
        };
        return (clock, state, evaluated, view);
    }

    private static void DisplayHighlightText(string text, TerminalOutput terminal, TerminalHighlightView view,
        Window window, params TerminalSurface[] panes)
    {
        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(text));
        var snapshot = terminal.GetRows();
        foreach (var pane in panes) pane.UpdateSnapshotPosition(snapshot);
        view.SetSnapshot(snapshot);
        window.UpdateLayout();
    }

    private static TerminalSnapshot RewriteAcrossWidths(TerminalOutput terminal, int width)
    {
        terminal.Resize(4, 3);
        terminal.Receive(TerminalReceiveSource.Data, "\r\u001b[2KB"u8);
        terminal.Resize(5, 3);
        if (width != 5) terminal.Resize(width, 3);
        var snapshot = terminal.GetRows();
        if (string.Concat(snapshot) != "ABCDB" || snapshot.TextRowCount != (width == 5 ? 1 : 2) ||
            snapshot.IsSoftWrapped(0) != (width != 5))
            throw new InvalidOperationException("Expected the same wrapped text after restoring the width.");
        return snapshot;
    }

    private static TerminalSnapshot WriteWrapMark(TerminalOutput terminal, bool trailing, bool initial = false)
    {
        if (!initial) terminal.Receive(TerminalReceiveSource.Data, "\u001b[H\u001b[2J"u8);
        terminal.Receive(TerminalReceiveSource.Data, trailing
            ? "XYZA\uFEFFB"u8
            : "XYZAB\u001b[2;1H\uFEFF"u8);
        var snapshot = terminal.GetRows();
        if (snapshot.TextRowCount != 2 || !snapshot.IsSoftWrapped(0) ||
            snapshot[0] != (trailing ? "XYZA\uFEFF" : "XYZA") || snapshot[1] != (trailing ? "B" : "\uFEFFB"))
            throw new InvalidOperationException("Expected the same logical text with U+FEFF on opposite sides of the wrap.");
        return snapshot;
    }

    private static async Task CheckCombiningMarkHighlightAsync()
    {
        var pane = new TerminalSurface();
        var (clock, state, evaluated, view) = TimedHighlights(pane.Dispatcher);
        var window = new Window { ShowActivated = false, Width = 420, Height = 195, Content = pane.Scroller };
        var terminal = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 3);
        try
        {
            window.Show();
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Accent", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "B", "B", true, false, new(null, 0x00FF00, null, null))]));
            view.Attach(pane);
            DisplayHighlightText("e\u001b[2G\u0301B", terminal, view, window, pane);
            clock.Advance(99);
            DisplayHighlightText("\r\u001b[2Ke\u0301B", terminal, view, window, pane);
            await view.UpdateAsync();
            if (evaluated.Count != 0) throw new InvalidOperationException("Joining the accent started matching early.");
            clock.Advance(1);
            await view.UpdateAsync();
            CheckHighlightedCells(pane, Colors.Lime, [(0, 1)]);
            DisplayHighlightText("\r\u001b[2Ke\u001b[2G\u0301B", terminal, view, window, pane);
            CheckHighlightedCells(pane, Colors.Lime, [(0, 2)]);
            clock.Advance(100);
            await view.UpdateAsync();
            if (evaluated is not ["e\u0301B"]) throw new InvalidOperationException("The unchanged text required another match.");
        }
        finally { view.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private static async Task CheckHighlightAcrossMarkBoundaryAsync()
    {
        var pane = new TerminalSurface();
        var (clock, state, evaluated, view) = TimedHighlights(pane.Dispatcher);
        var window = new Window { ShowActivated = false, Width = 420, Height = 195, Content = pane.Scroller };
        var terminal = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 3);
        try
        {
            window.Show();
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Boundary", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "B", "B", true, false, new(null, 0x00FF00, null, null))]));
            view.Attach(pane);
            Show(false, initial: true);
            foreach (bool trailing in new[] { true, false, true })
            {
                clock.Advance(33);
                Show(trailing);
                await view.UpdateAsync();
                if (evaluated.Count != 0) throw new InvalidOperationException("A wrap mark triggered early matching.");
            }
            clock.Advance(1);
            await view.UpdateAsync();
            // Erasing the screen can also expose a paint-only row.
            if (evaluated.Count(text => text == "XYZA\uFEFF") != 1 ||
                view.CaptureAiRow(2) is not { Spans.Length: 1 })
                throw new InvalidOperationException($"Wrap mark at 100 ms: expected a match on B, evaluated {evaluated.Count} lines.");
            foreach (bool trailing in new[] { false, true })
            {
                Show(trailing);
                if (view.CaptureAiRow(2) is not { } result || result.Spans.Span is not [var match] ||
                    match.Start != (trailing ? 0 : 1) || match.End != match.Start + 1)
                    throw new InvalidOperationException("The B match did not follow its UTF-16 offset after the rewrite.");
                CheckHighlightedCells(pane, Colors.Lime, [(1, 0)]);
            }
            clock.Advance(100);
            await view.UpdateAsync();
            if (evaluated.Count(text => text.Length != 0) != 1)
                throw new InvalidOperationException("The wrap mark caused repeated matching.");
        }
        finally { view.Detach(); window.Close(); terminal.ReleaseNativeState(); }

        void Show(bool trailing, bool initial = false)
        {
            var snapshot = WriteWrapMark(terminal, trailing, initial);
            pane.UpdateSnapshotPosition(snapshot);
            view.SetSnapshot(snapshot);
            window.UpdateLayout();
        }
    }

    private static async Task CheckReflowedHighlightRewriteAsync()
    {
        var pane = new TerminalSurface();
        var (clock, state, evaluated, view) = TimedHighlights(pane.Dispatcher);
        var window = new Window { ShowActivated = false, Width = 420, Height = 195, Content = pane.Scroller };
        var terminal = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 3);
        try
        {
            window.Show();
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Rewrite", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "B", "B", true, false, new(null, 0x00FF00, null, null))]));
            view.Attach(pane);
            DisplayHighlightText("ABCDB", terminal, view, window, pane);
            clock.Advance(99);
            Rewrite(5);
            await view.UpdateAsync();
            if (evaluated.Count != 0) throw new InvalidOperationException("A reflowed rewrite allowed early matching.");
            clock.Advance(1);
            await view.UpdateAsync();
            if (evaluated is not ["ABCDB"]) throw new InvalidOperationException("An identical continuation rewrite restarted the wait.");
            CheckHighlightedCells(pane, Colors.Lime, [(0, 1), (0, 4)]);
            Rewrite(4);
            CheckHighlightedCells(pane, Colors.Lime, [(0, 1), (1, 0)]);
            Rewrite(5);
            CheckHighlightedCells(pane, Colors.Lime, [(0, 1), (0, 4)]);
            if (view.CaptureAiRow(1) is not { Spans.Length: 2 })
                throw new InvalidOperationException("The widened logical line lost one or both matches.");
            Rewrite(3);
            CheckHighlightedCells(pane, Colors.Lime, [(0, 1), (1, 1)]);
            Rewrite(4);
            CheckHighlightedCells(pane, Colors.Lime, [(0, 1), (1, 0)]);
            if (view.CaptureAiRow(2) is not { Spans.Length: 1 })
                throw new InvalidOperationException("An identical reflowed continuation lost its completed result.");
            clock.Advance(100);
            await view.UpdateAsync();
            if (evaluated.Count != 1) throw new InvalidOperationException("Reflow repeated the logical line evaluation.");
        }
        finally { view.Detach(); window.Close(); terminal.ReleaseNativeState(); }

        void Rewrite(int width)
        {
            var snapshot = RewriteAcrossWidths(terminal, width);
            pane.UpdateSnapshotPosition(snapshot);
            view.SetSnapshot(snapshot);
            window.UpdateLayout();
        }
    }

    private static async Task CheckReflowedPrefetchAsync()
    {
        var pane = new TerminalSurface();
        var state = new TerminalHighlightState();
        using var done = new ManualResetEventSlim();
        int target = -1, evaluations = 0;
        bool matching = false;
        var view = new TerminalHighlightView(pane.Dispatcher, state, new HistoryClock())
        {
            EvaluationStarted = (_, row) =>
            {
                matching = row == target;
                if (matching) Interlocked.Increment(ref evaluations);
            },
            EvaluationFinished = () => { if (matching) done.Set(); }
        };
        var window = new Window { ShowActivated = false, Width = 420, Height = 195, Content = pane.Scroller };
        var terminal = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 80);
        try
        {
            window.Show();
            view.Attach(pane);
            DisplayHighlightText("\u001b[60;1Hend", terminal, view, window, pane);
            pane.ScrollToRow(0);
            window.UpdateLayout();
            target = pane.VisibleRows().End;
            DisplayHighlightText($"\u001b[{target + 1};1HABCDB", terminal, view, window, pane);
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Prefetch", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "B", "B", true, false, new(null, 0x00FF00, null, null))]));
            await view.UpdateAsync();
            if (evaluations != 0) throw new InvalidOperationException("The reflow fixture must start outside the viewport.");
            var pass = view.UpdateAsync();
            if (!done.Wait(TimeSpan.FromSeconds(3))) throw new InvalidOperationException("The first prefetched line did not finish.");
            // Reflow before the worker can publish, then split the cached line again.
            terminal.Receive(TerminalReceiveSource.Data, "\r\u001b[2KB"u8);
            Show(5);
            await pass;
            if (view.CaptureAiRow(target + 1) is not { Spans.Length: 2 })
                throw new InvalidOperationException("An unpublished prefetched result was lost during reflow.");
            Show(3);
            pane.ScrollToRow(target);
            window.UpdateLayout();
            if (evaluations != 1 || view.CaptureAiRow(target + 2) is not { Spans.Length: 1 })
                throw new InvalidOperationException("Moving into the reflowed prefetched line lost its completed match.");
            CheckHighlightedCells(pane, Colors.Lime, [(target, 1), (target + 1, 1)]);
        }
        finally { view.Detach(); window.Close(); terminal.ReleaseNativeState(); }

        void Show(int width)
        {
            terminal.Resize(width, 80);
            var snapshot = terminal.GetRows();
            pane.UpdateSnapshotPosition(snapshot);
            view.SetSnapshot(snapshot);
            window.UpdateLayout();
        }
    }

    private static async Task CheckDisconnectedHighlightZoomAsync()
    {
        var tab = new TerminalTab("highlight-zoom-fixture.ttty");
        var window = new Window { ShowActivated = false, Width = 510, Height = 270, Content = tab };
        var terminal = new TerminalOutput(columns: 200, retainedRowLimit: 500, screenRows: 500);
        var (clock, state, evaluated, view) = TimedHighlights(window.Dispatcher);
        try
        {
            window.Show();
            var pane = FindControls<TerminalSurface>(tab).Single();
            pane.SetConnected(true);
            view.Attach(pane);
            DisplayHighlightText("\u001b[500;1Hend", terminal, view, window, pane);
            await window.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle);
            pane.ScrollToRow(0);
            window.UpdateLayout();
            await window.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle);
            int firstHidden = pane.VisibleRows().End;
            int oldLimit = firstHidden + 10 * pane.PageRowCount;
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Zoom", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "Error", "ERROR", true, false, new(null, 0x00FF00, null, null))]));
            await view.UpdateAsync();
            await view.UpdateAsync();
            if (view.CaptureAiRow(oldLimit) is null || view.CaptureAiRow(oldLimit + 1) is not null)
                throw new InvalidOperationException("Expected ten prefetched pages before zoom.");
            DisplayHighlightText($"\u001b[{firstHidden + 1};1HERROR", terminal, view, window, pane);
            pane.SetConnected(false);
            if (pane.VisibleRows() != (0, firstHidden) || view.CaptureAiRow(firstHidden + 1) is not null || view.IsHighlighting)
                throw new InvalidOperationException($"Expected unchanged history before zoom, got {pane.VisibleRows()}, work={view.IsHighlighting}.");
            evaluated.Clear();
            double height = pane.ViewportHeight;
            tab.Zoom(-6);
            window.UpdateLayout();
            var (first, end) = pane.VisibleRows();
            int newLimit = end + 10 * pane.PageRowCount;
            if (pane.ViewportHeight != height || first != 0 || end <= firstHidden || newLimit <= oldLimit || newLimit >= 500)
                throw new InvalidOperationException($"Expected more rows in the same height. Height {height} to {pane.ViewportHeight}, " +
                    $"rows [0,{firstHidden}) to [{first},{end}), limits {oldLimit} to {newLimit}.");
            clock.Advance(99);
            await view.UpdateAsync();
            if (evaluated.Count != 0 || view.CaptureAiRow(firstHidden + 1) is not null)
                throw new InvalidOperationException("Zoom bypassed the visible row idle delay.");
            clock.Advance(1);
            await view.UpdateAsync();
            if (view.CaptureAiRow(firstHidden + 1) is not { Spans.Length: 1 } || evaluated is not ["ERROR"])
                throw new InvalidOperationException("Zoom after disconnection left the newly visible row unevaluated.");
            await view.UpdateAsync();
            if (view.CaptureAiRow(newLimit) is null || view.CaptureAiRow(newLimit + 1) is not null)
                throw new InvalidOperationException("Zoom did not extend prefetch to ten new pages.");
            tab.Zoom(0);
            window.UpdateLayout();
            if (view.CaptureAiRow(newLimit) is not null || view.CaptureAiRow(firstHidden + 1) is not { Spans.Length: 1 })
                throw new InvalidOperationException("Restoring zoom retained a distant line or evicted a nearby one.");
            foreach (int row in new[] { 40, 350 })
            {
                pane.ScrollToRow(row);
                window.UpdateLayout();
                foreach (int zoom in new[] { -6, 0 })
                {
                    tab.Zoom(zoom);
                    window.UpdateLayout();
                    if (pane.VisibleRows().First != row)
                        throw new InvalidOperationException($"Zoom moved the history anchor from {row} to {pane.VisibleRows().First}.");
                }
            }
            pane.ScrollToEnd();
            window.UpdateLayout();
            foreach (int zoom in new[] { -6, 0 })
            {
                tab.Zoom(zoom);
                window.UpdateLayout();
                if (pane.VisibleRows().End != 500)
                    throw new InvalidOperationException("Zoom stopped following the last row.");
            }
        }
        finally
        {
            view.Detach();
            await tab.ReleaseRemovedOutputAsync();
            window.Close();
            terminal.ReleaseNativeState();
        }
    }

    private static async Task CheckPaintOnlyHighlightDeadlineAsync()
    {
        var pane = new TerminalSurface();
        var (clock, state, evaluated, view) = TimedHighlights(pane.Dispatcher);
        var window = new Window { ShowActivated = false, Width = 420, Height = 195, Content = pane.Scroller };
        var terminal = new TerminalOutput(columns: 8, retainedRowLimit: 100, screenRows: 3);
        try
        {
            window.Show();
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Paint", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "A", "A", true, false, new(0x00FF00, null, null, null))]));
            view.Attach(pane);
            DisplayHighlightText("A", terminal, view, window, pane);
            if (pane.Snapshot!.Count != 1) throw new InvalidOperationException("Expected one row before painting.");
            clock.Advance(99);
            DisplayHighlightText("\u001b[44m\u001b[J\u001b[m", terminal, view, window, pane);
            if (pane.VisibleRows() != (0, 3) || pane.Snapshot is not { TextRowCount: 1 })
                throw new InvalidOperationException("Expected two visible paint-only rows.");
            await view.UpdateAsync();
            if (evaluated.Count != 0) throw new InvalidOperationException("Painting bypassed the idle delay.");
            clock.Advance(1);
            await view.UpdateAsync();
            if (view.CaptureAiRow(1) is not { Spans.Length: 1 } || evaluated.Count(line => line == "A") != 1)
                throw new InvalidOperationException("Painting empty rows delayed A past the original 100 ms deadline.");
            evaluated.Clear();
            DisplayHighlightText("A", terminal, view, window, pane);
            foreach (int color in new[] { 41, 42, 44 })
            {
                clock.Advance(30);
                DisplayHighlightText($"\u001b[{color}m\u001b[J\u001b[m", terminal, view, window, pane);
            }
            clock.Advance(9);
            terminal.Resize(8, 1);
            terminal.Resize(8, 3);
            DisplayHighlightText("\u001b[m", terminal, view, window, pane);
            await view.UpdateAsync();
            if (pane.Snapshot!.Count != 1 || evaluated.Count != 0)
                throw new InvalidOperationException("Expected the paint-only rows to disappear before the deadline.");
            clock.Advance(1);
            await view.UpdateAsync();
            if (evaluated is not ["AA"] || view.CaptureAiRow(1) is not { Spans.Length: 2 })
                throw new InvalidOperationException("Repeated color changes or shrinking the painted area delayed AA.");
        }
        finally { view.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private static async Task CheckPaintOnlyScrollDeadlineAsync()
    {
        var panes = new[] { new TerminalSurface(), new TerminalSurface() };
        var (clock, state, evaluated, view) = TimedHighlights(panes[0].Dispatcher);
        var stack = new UniformGrid { Rows = 2, Children = { panes[0].Scroller, panes[1].Scroller } };
        var window = new Window { ShowActivated = false, Width = 960, Height = 440, Content = stack };
        var terminal = new TerminalOutput(columns: 80, retainedRowLimit: 100, screenRows: 24);
        string line = new('X', 1681);
        string firstRow = line[..80];
        try
        {
            window.Show();
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Paint", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "Tail", "X$", true, false, new(0x00FF00, null, null, null))]));
            foreach (var pane in panes) view.Attach(pane);
            DisplayHighlightText(line, terminal, view, window, panes);
            double rowHeight = panes[0].ExtentHeight / 22;
            window.Height += 2 * (10.5 * rowHeight - panes[0].ViewportHeight);
            window.UpdateLayout();
            if (panes.Any(pane => pane.VisibleRows() != (12, 22)))
                throw new InvalidOperationException("Expected both panes to follow the last ten rows of the wrapped line.");
            clock.Advance(99);
            DisplayHighlightText("\u001b[44m\u001b[J", terminal, view, window, panes);
            if (panes.Any(pane => pane.VisibleRows() != (14, 24) || pane.Snapshot!.TextRowCount != 22))
                throw new InvalidOperationException("Painting the last two rows did not scroll both panes.");
            clock.Advance(1);
            await view.UpdateAsync();
            if (evaluated.Count != 0) throw new InvalidOperationException("Following painted rows kept the old deadline.");
            clock.Advance(98);
            await view.UpdateAsync();
            if (evaluated.Count != 0) throw new InvalidOperationException("The automatic scroll waited less than 100 ms.");
            clock.Advance(1);
            await view.UpdateAsync();
            if (evaluated.Count(text => text == firstRow) != 1 || view.CaptureAiRow(22) is not { Spans.Length: 1 })
                throw new InvalidOperationException("The scrolled line missed the new idle deadline.");

            // Clear the paint while matching is queued behind search. The
            // reverse movement must also cancel work that has not started.
            evaluated.Clear();
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Repaint", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "Tail", "XX$", true, false, new(0x00FF00, null, null, null))]));
            Task queued = Task.CompletedTask;
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(3));
            await WithSearchWorkersHeldAsync(deadline.Token, () =>
            {
                queued = view.UpdateAsync();
                if (queued.IsCompleted) throw new InvalidOperationException("Expected a queued visible evaluation.");
                terminal.Resize(80, 22);
                terminal.Resize(80, 24);
                DisplayHighlightText("\u001b[m", terminal, view, window, panes);
                if (panes.Any(pane => pane.VisibleRows() != (12, 22)))
                    throw new InvalidOperationException("Removing the painted rows did not restore the wrapped viewport.");
            });
            await queued;
            clock.Advance(99);
            await view.UpdateAsync();
            if (evaluated.Count != 0) throw new InvalidOperationException("Queued work bypassed the reverse scroll deadline.");
            clock.Advance(1);
            await view.UpdateAsync();
            if (evaluated.Count(text => text == firstRow) != 1)
                throw new InvalidOperationException("The reverse scroll missed the new idle deadline.");
        }
        finally { view.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private static async Task CheckPaneHighlightDelayAsync()
    {
        var pane = new TerminalSurface();
        var (clock, state, evaluated, view) = TimedHighlights(pane.Dispatcher);
        var live = new TerminalSurface();
        var columns = new UniformGrid { Columns = 2, Children = { pane.Scroller, live.Scroller } };
        var window = new Window { ShowActivated = false, Width = 1000, Height = 215, Content = columns };
        var terminal = new TerminalOutput(columns: 40, retainedRowLimit: 400, screenRows: 8);
        var rule = new TerminalHighlightRule(Guid.NewGuid(), "Error", "ERROR", true, false, new(0xFF0000, null, null, null));
        var set = new HighlightSet(Guid.NewGuid(), "Timing", true, [rule]);
        view.Attach(pane);
        try
        {
            window.Show();
            Display(string.Join("\r\n", Enumerable.Range(0, 340).Select(i => $"ERROR {i}")));
            state.SetRules(set);
            await view.UpdateAsync();
            evaluated.Clear();
            Display("!");
            clock.Advance(50);
            Display("\r\nERROR live");
            clock.Advance(50);
            pane.ScrollToRow(4);
            window.UpdateLayout();
            clock.Advance(99);
            await view.UpdateAsync();
            if (evaluated.Count != 0)
                throw new InvalidOperationException("Manual scrolling allowed evaluation before the pane was idle.");
            clock.Advance(1);
            await view.UpdateAsync();
            if (!evaluated.Contains("ERROR 4"))
                throw new InvalidOperationException("The history pane missed its idle deadline.");
            view.Attach(live);
            await view.UpdateAsync();
            evaluated.Clear();
            for (int i = 0; i < 7; i++)
            {
                clock.Advance(50);
                Display($"\r\nERROR live {i}");
                if (i < 4)
                {
                    pane.ScrollToRow(162 + i);
                    window.UpdateLayout();
                }
                await view.UpdateAsync();
                if (i < 5 && evaluated.Count != 0)
                    throw new InvalidOperationException("A pane started matching while both were moving.");
            }
            if (!evaluated.Contains("ERROR 165") || evaluated.Any(text => text.Contains("live")))
                throw new InvalidOperationException("Only the idle history pane should evaluate amid continuing live output.");
            evaluated.Clear();
            Display(string.Concat(Enumerable.Repeat("\r\nERROR live", 52)));
            pane.ScrollToRow(25);
            window.UpdateLayout();
            for (int i = 0; i < 3; i++)
            {
                clock.Advance(50);
                Display("\r\nERROR live");
                await view.UpdateAsync();
            }
            int first = pane.VisibleRows().First;
            if (first != 22 || pane.Snapshot![first] != "ERROR 25" || !evaluated.Contains("ERROR 25"))
                throw new InvalidOperationException("A retained row changed its buffer index and delayed the anchored pane.");
            evaluated.Clear();
            clock.Advance(99);
            await view.UpdateAsync();
            if (evaluated.Any(text => text.Contains("live")))
                throw new InvalidOperationException("Following output allowed early matching.");
            clock.Advance(1);
            await view.UpdateAsync();
            if (view.CaptureAiRow(8) is not { Spans.Length: 1 })
                throw new InvalidOperationException("Following output missed the common deadline.");

            pane.ScrollToRow(360);
            window.UpdateLayout();
            for (int i = 0; i < 3; i++)
            {
                clock.Advance(50);
                Display($"\r\nERROR live {i}");
            }
            await view.UpdateAsync();
            await view.UpdateAsync();
            if (view.CaptureAiRow(8) is not { Spans.Length: 1 })
                throw new InvalidOperationException("History prefetch missed the waiting live pane.");
            evaluated.Clear();
            for (int i = 0; i < 5; i++)
            {
                clock.Advance(50);
                Display("\r\nERROR live");
                await view.UpdateAsync();
                if (view.CaptureAiRow(8) is not null || evaluated.Count != 0)
                    throw new InvalidOperationException("An edit confined to completed prefetch restarted background matching.");
            }
            clock.Advance(100);
            await view.UpdateAsync();
            evaluated.Clear();
            pane.ScrollToEnd();
            window.UpdateLayout();
            if (view.CaptureAiRow(8) is not { Spans.Length: 1 })
                throw new InvalidOperationException("A shared line lost its color during a scroll.");
            Display(" shared");
            clock.Advance(50);
            pane.ScrollToRow(75);
            window.UpdateLayout();
            pane.ScrollToEnd();
            window.UpdateLayout();
            clock.Advance(50);
            await view.UpdateAsync();
            if (view.CaptureAiRow(8) is not { Spans.Length: 1 } || evaluated.Count(text => text.EndsWith("shared")) != 1)
                throw new InvalidOperationException("A ready pane did not supply the shared line to its waiting neighbor.");
            clock.Advance(50);
            await view.UpdateAsync();
            if (evaluated.Count(text => text.EndsWith("shared")) != 1)
                throw new InvalidOperationException("The second pane repeated an evaluation.");

            pane.SetPresentationEnabled(false);
            live.SetPresentationEnabled(false);
            if (view.CaptureAiRow(8) is not null)
                throw new InvalidOperationException("Leaving the last pane did not evict the shared result.");
            evaluated.Clear();
            live.SetPresentationEnabled(true);
            clock.Advance(99);
            await view.UpdateAsync();
            if (evaluated.Count != 0)
                throw new InvalidOperationException("Reactivating a tab bypassed the idle delay.");
            clock.Advance(1);
            await view.UpdateAsync();
            if (evaluated.Count(text => text.EndsWith("shared")) != 1)
                throw new InvalidOperationException("Returning to an evicted line did not evaluate it again.");

            evaluated.Clear();
            Display("\u001b[?1049h\u001b[HERROR");
            clock.Advance(100);
            await view.UpdateAsync();
            if (!live.Snapshot!.IsAlternateScreen || evaluated.Count != 0 || view.CaptureAiRow(1) is not null)
                throw new InvalidOperationException("The alternate screen received regular-expression highlighting.");
            Display("\u001b[?1049l");
            clock.Advance(99);
            await view.UpdateAsync();
            if (live.Snapshot!.IsAlternateScreen || evaluated.Count != 0 || view.CaptureAiRow(8) is not null)
                throw new InvalidOperationException("Returning to the normal screen bypassed the idle delay.");
            clock.Advance(1);
            await view.UpdateAsync();
            if (evaluated.Count(text => text.EndsWith("shared")) != 1 || view.CaptureAiRow(8) is not { Spans.Length: 1 })
                throw new InvalidOperationException("The normal screen missed the deadline after leaving the alternate screen.");

            Display("!");
            var replacement = rule with { Pattern = "shared!" };
            state.SetRules(set with { Rules = [replacement] });
            await view.UpdateAsync();
            if (view.CaptureAiRow(8) is not { Spans.Length: 1 })
                throw new InvalidOperationException("Saving a matching rule did not bypass the idle delay.");
            state.Suspend([rule.Id]);
            Display("?");
            state.Resume();
            await view.UpdateAsync();
            if (view.CaptureAiRow(8) is not { Spans.Length: 1 })
                throw new InvalidOperationException("Resuming suspended rules did not bypass the idle delay.");
        }
        finally { view.Detach(); window.Close(); terminal.ReleaseNativeState(); }

        void Display(string text) => DisplayHighlightText(text, terminal, view, window, pane, live);
    }

    private static async Task CheckWrappedPaneDeadlineAsync()
    {
        var pane = new TerminalSurface();
        var (clock, state, evaluated, view) = TimedHighlights(pane.Dispatcher);
        var window = new Window { ShowActivated = false, Width = 410, Height = 190, Content = pane.Scroller };
        var terminal = new TerminalOutput(columns: 80, retainedRowLimit: 100, screenRows: 40);
        var rule = new TerminalHighlightRule(Guid.NewGuid(), "Error", "ERROR", true, false, new(0xFF0000, null, null, null));
        state.SetRules(new HighlightSet(Guid.NewGuid(), "Timing", true, [rule]));
        try
        {
            window.Show();
            Display("ERROR" + new string('x', 80 * 23) + "\r\nother");
            pane.ScrollToRow(3);
            window.UpdateLayout();
            view.Attach(pane);
            clock.Advance(99);
            await ExpectPending("opening the pane");
            pane.ScrollToRow(4);
            window.UpdateLayout();
            if (pane.VisibleRows().First != 4 || pane.VisibleRows().End >= 24)
                throw new InvalidOperationException("Expected only a middle fragment of the wrapped line.");
            clock.Advance(99);
            await ExpectPending("scrolling within one logical output line");
            var before = pane.VisibleRows();
            window.Height += 40;
            window.UpdateLayout();
            if (pane.VisibleRows().End <= before.End || pane.VisibleRows().End >= 24)
                throw new InvalidOperationException("Expected to uncover more of the same wrapped line.");
            clock.Advance(99);
            await ExpectPending("enlarging a pane within one logical output line");
            var lower = new TerminalSurface();
            var enlarged = pane.VisibleRows();
            using (view.ChangeLayout(window))
            {
                window.Content = null;
                var split = new SplitLayout(pane.Scroller);
                split.Split(pane.Scroller, lower.Scroller, Orientation.Vertical);
                window.Content = split;
            }
            if (pane.VisibleRows().End >= enlarged.End || !pane.IsPresentationActive)
                throw new InvalidOperationException("The stacked split did not reduce the visible fragment.");
            clock.Advance(99);
            await ExpectPending("splitting within one logical output line");
            using (view.ChangeLayout(window))
            {
                var split = (SplitLayout)window.Content;
                split.Remove(lower.Scroller);
                split.Children.Remove(pane.Scroller);
                window.Content = pane.Scroller;
            }
            if (pane.VisibleRows() != enlarged)
                throw new InvalidOperationException("Removing the stacked split did not restore the previous viewport.");
            clock.Advance(99);
            await ExpectPending("removing the stacked split within one logical output line");
            Display("\u001b[1;6Hy");
            clock.Advance(50);
            Display("\u001b[1;6Hy\u001b[25;1H!");
            pane.Scroller.ScrollToRightEnd();
            window.UpdateLayout();
            clock.Advance(49);
            await ExpectPending("editing an offscreen fragment");
            clock.Advance(1);
            await view.UpdateAsync();
            if (view.CaptureAiRow(1) is not { Spans.Length: 1 } || evaluated.Count != 1)
                throw new InvalidOperationException("An identical rewrite, offscreen edit or horizontal scroll delayed evaluation.");
            window.Height -= 40;
            window.UpdateLayout();
            if (view.CaptureAiRow(1) is not { Spans.Length: 1 })
                throw new InvalidOperationException("Resizing a pane discarded a valid highlight.");
            Display("\u001b[25;1H\u001b[2KERROR\u001b[40;1H.");
            pane.ScrollToRow(23);
            window.UpdateLayout();
            clock.Advance(50);
            Display("\u001b[25;1H\u001b[2KERROR\u001b[40;1H?");
            clock.Advance(50);
            await view.UpdateAsync();
            if (view.CaptureAiRow(25) is not { Spans.Length: 1 })
                throw new InvalidOperationException("An identical visible rewrite paired with a separate edit moved the deadline.");
            Display("\u001b[25;1H\u001b[2KERROR\u001b[40;1H!");
            if (view.CaptureAiRow(25) is not { Spans.Length: 1 })
                throw new InvalidOperationException("An identical visible rewrite paired with a hidden edit lost its cached highlight.");
        }
        finally { view.Detach(); window.Close(); terminal.ReleaseNativeState(); }

        async Task ExpectPending(string reason)
        {
            await view.UpdateAsync();
            if (evaluated.Count != 0)
                throw new InvalidOperationException($"Evaluation started too soon after {reason}.");
        }

        void Display(string text) => DisplayHighlightText(text, terminal, view, window, pane);
    }

    private static async Task CheckSupersededPrefetchAsync()
    {
        var pane = new TerminalSurface();
        var state = new TerminalHighlightState();
        var clock = new HistoryClock();
        var started = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        using var resume = new ManualResetEventSlim();
        var evaluated = new List<string>();
        var view = new TerminalHighlightView(pane.Dispatcher, state, clock)
        {
            EvaluationStarted = (snapshot, row) => evaluated.Add(snapshot[row]),
            PrefetchStarted = (_, _) =>
            {
                if (!started.TrySetResult()) return;
                if (!resume.Wait(TimeSpan.FromSeconds(5))) throw new TimeoutException("The offscreen edit did not arrive.");
                Thread.Sleep(25); // End this slice before visiting the edited row.
            }
        };
        var terminal = new TerminalOutput(columns: 40, retainedRowLimit: 100, screenRows: 40);
        var window = new Window { ShowActivated = false, Width = 580, Height = 240, Content = pane.Scroller };
        try
        {
            window.Show();
            view.Attach(pane);
            DisplayHighlightText("first\u001b[39;1HKEEP\r\nOLD", terminal, view, window, pane);
            pane.ScrollToRow(0);
            window.UpdateLayout();
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Prefetch", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "Tail", "KEEP|OLD|NEW", true, false, new(null, 0x00FF00, null, null))]));
            await view.UpdateAsync();
            var pass = view.UpdateAsync();
            try
            {
                await started.Task.WaitAsync(TimeSpan.FromSeconds(5));
                DisplayHighlightText("\r\u001b[2KNEW", terminal, view, window, pane);
            }
            finally { resume.Set(); await pass; }
            clock.Advance(100);
            await view.UpdateAsync();
            if (evaluated.Contains("OLD") || evaluated.Contains("NEW") || view.CaptureAiRow(40) is not null)
                throw new InvalidOperationException("Prefetch started a superseded match or followed its offscreen replacement.");
            if (view.CaptureAiRow(39) is not { Spans.Length: 1 })
                throw new InvalidOperationException("An offscreen edit prevented prefetch of the unchanged neighbor.");
            pane.ScrollToEnd();
            window.UpdateLayout();
            clock.Advance(99);
            await view.UpdateAsync();
            if (evaluated.Contains("NEW")) throw new InvalidOperationException("The replacement bypassed the scroll delay.");
            clock.Advance(1);
            await view.UpdateAsync();
            if (evaluated.Count(text => text == "NEW") != 1 || view.CaptureAiRow(40) is not { Spans.Length: 1 })
                throw new InvalidOperationException("The replacement was not evaluated at its visible deadline.");
        }
        finally { view.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private static async Task CheckHighlightDuringPrefetchAsync()
    {
        var history = new TerminalSurface();
        var live = new TerminalSurface();
        var state = new TerminalHighlightState();
        var clock = new HistoryClock();
        var laterLine = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        using var resume = new ManualResetEventSlim();
        int target = -1, timeouts = 0;
        var highlight = new TerminalHighlightView(history.Dispatcher, state, clock)
        {
            RuleTimedOut = _ => Interlocked.Increment(ref timeouts),
            PrefetchStarted = (_, row) =>
            {
                if (row != target + 2) return;
                laterLine.TrySetResult();
                if (!resume.Wait(TimeSpan.FromSeconds(5)))
                    throw new TimeoutException("The dispatcher did not sample the completed prefetch slice.");
            }
        };
        var terminal = new TerminalOutput(columns: 200, retainedRowLimit: 100, screenRows: 100);
        var window = new Window { ShowActivated = false, Width = 950, Height = 245,
            Content = new UniformGrid { Columns = 2, Children = { history.Scroller, live.Scroller } } };
        try
        {
            window.Show();
            DisplayHighlightText("first\u001b[100;1Hlast", terminal, highlight, window, history, live);
            history.ScrollToRow(0);
            window.UpdateLayout();
            target = history.VisibleRows().End;
            string slow = new string('a', 160) + "!";
            DisplayHighlightText($"\u001b[{target + 1};1HERROR\r\n{slow}\r\n{slow}", terminal, highlight, window, history, live);
            live.ScrollToRow(target);
            window.UpdateLayout();
            highlight.Attach(history);
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Early publication", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "Error", "ERROR", true, false, new(null, 0x00FF00, null, null)),
                 new TerminalHighlightRule(Guid.NewGuid(), "Slow", "^(a+)+$", true, false, new(0xFF0000, null, null, null))]));
            await highlight.UpdateAsync();
            highlight.Attach(live);
            var prefetch = highlight.UpdateAsync();
            try
            {
                await laterLine.Task.WaitAsync(TimeSpan.FromSeconds(5));
                clock.Advance(50);
                DisplayHighlightText($"\u001b[{live.VisibleRows().End};1Hmore", terminal, highlight, window, history, live);
                if (timeouts != 1 || state.Suspended.Count != 0)
                    throw new InvalidOperationException("Expected one skipped timeout before the later prefetch line.");
                if (highlight.CaptureAiRow(target + 1) is not { Spans.Length: 1 })
                    throw new InvalidOperationException("A completed prefetch slice was unavailable while later lines were still matching.");
                CheckHighlightedCells(live, Colors.Lime, [(target, 0)], span: 5);
            }
            finally
            {
                resume.Set();
                await prefetch;
            }
        }
        finally { highlight.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private enum PrefetchInterruption { Scroll, Hide, EditRules }

    private static async Task CheckInterruptedHighlightPrefetchAsync(PrefetchInterruption transition)
    {
        var pane = new TerminalSurface();
        var state = new TerminalHighlightState();
        var clock = new HistoryClock();
        using var slice = new ManualResetEventSlim();
        bool prefetching = false;
        int firstRowStarts = 0;
        var highlight = new TerminalHighlightView(pane.Dispatcher, state, clock)
        {
            EvaluationStarted = (_, row) => { if (row == 0) Interlocked.Increment(ref firstRowStarts); },
            PrefetchStarted = (_, _) => prefetching = true,
            EvaluationFinished = () =>
            {
                if (!prefetching || slice.IsSet) return;
                // End a real cooperative slice after the first prefetched line.
                Thread.Sleep(25);
                slice.Set();
            }
        };
        var terminal = new TerminalOutput(columns: 40, retainedRowLimit: 400, screenRows: 400);
        var window = new Window { ShowActivated = false, Width = 600, Height = 220, Content = pane.Scroller };
        try
        {
            window.Show();
            highlight.Attach(pane);
            DisplayHighlightText("ERROR\u001b[400;1Hend", terminal, highlight, window, pane);
            var set = new HighlightSet(Guid.NewGuid(), "Interrupted", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "Error", "ERROR", true, false, new(0xFF0000, null, null, null))]);
            state.SetRules(set);
            await highlight.UpdateAsync();
            var pass = highlight.UpdateAsync();
            if (!slice.Wait(TimeSpan.FromSeconds(3)) || !TerminalHighlightView.Workers.Wait(0))
                throw new InvalidOperationException("Expected one available worker during prefetch.");
            try
            {
                // Interrupt before the dispatcher accepts the slice. The old pass
                // would need to yield because the second worker is occupied.
                if (transition == PrefetchInterruption.Hide)
                {
                    pane.SetPresentationEnabled(false);
                    await pass;
                    if (highlight.IsHighlighting)
                        throw new InvalidOperationException("An interrupted prefetch rescheduled a hidden pane.");
                    return;
                }
                if (transition == PrefetchInterruption.EditRules)
                {
                    state.SetRules(set with { Rules = [set.Rules[0] with { Pattern = "end" }] });
                    await pass;
                    await highlight.UpdateAsync();
                    if (highlight.CaptureAiRow(400) is not { Spans.Length: 1 })
                        throw new InvalidOperationException("An interrupted prefetch delayed a saved rule change.");
                    return;
                }
                if (transition != PrefetchInterruption.Scroll) throw new ArgumentOutOfRangeException(nameof(transition));
                pane.ScrollToRow(0);
                window.UpdateLayout();
                await pass;
                clock.Advance(20);
                await highlight.UpdateAsync();
                if (firstRowStarts != 0)
                    throw new InvalidOperationException("An old prefetch retry triggered matching after 20 ms.");
                clock.Advance(79);
                await highlight.UpdateAsync();
                if (firstRowStarts != 0)
                    throw new InvalidOperationException("An interrupted prefetch shortened the new viewport's idle wait.");
                clock.Advance(1);
                await highlight.UpdateAsync();
                if (firstRowStarts != 1 || highlight.CaptureAiRow(1) is not { Spans.Length: 1 })
                    throw new InvalidOperationException("The new viewport missed its 100 ms deadline.");
            }
            finally { TerminalHighlightView.Workers.Release(); }
        }
        finally { highlight.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private static async Task CheckJoinedEmptyHighlightRowsAsync()
    {
        var pane = new TerminalSurface();
        var (clock, state, _, view) = TimedHighlights(pane.Dispatcher);
        var terminal = new TerminalOutput(columns: 3, retainedRowLimit: 100, screenRows: 6);
        var window = new Window { ShowActivated = false, Width = 460, Height = 235, Content = pane.Scroller };
        try
        {
            window.Show();
            view.Attach(pane);
            DisplayHighlightText("\r\n\r\n\r\nX", terminal, view, window, pane);
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Join", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "End", "Y", true, false, new(null, 0x00FF00, null, null))]));
            await view.UpdateAsync();
            if (view.CaptureAiRow(3) is not { Spans.Length: 0 } || pane.Snapshot!.IsSoftWrapped(1))
                throw new InvalidOperationException("Expected three separate empty lines above X.");
            // Join and erase the three rows before the next displayed frame.
            DisplayHighlightText("\u001b[1;1HAAAAAAA\u001b[2J\u001b[4;1HY", terminal, view, window, pane);
            clock.Advance(100);
            await view.UpdateAsync();
            if (!pane.Snapshot.IsSoftWrapped(1) || view.CaptureAiRow(3) is not { Spans.Length: 0 } ||
                view.CaptureAiRow(4) is not { Spans.Length: 1 })
                throw new InvalidOperationException("Joining empty lines prevented the next result from appearing.");
        }
        finally { view.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private static async Task CheckEmptyHighlightWrapAsync(string erase, string text, bool inFlight)
    {
        var pane = new TerminalSurface();
        var clock = new HistoryClock();
        var state = new TerminalHighlightState();
        using var done = new ManualResetEventSlim();
        int evaluations = 0;
        var highlight = new TerminalHighlightView(pane.Dispatcher, state, clock)
        {
            EvaluationStarted = (_, _) => Interlocked.Increment(ref evaluations),
            EvaluationFinished = done.Set
        };
        var terminal = new TerminalOutput(columns: 3, retainedRowLimit: 100, screenRows: 6);
        var window = new Window { ShowActivated = false, Width = 460, Height = 235, Content = pane.Scroller };
        try
        {
            window.Show();
            highlight.Attach(pane);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes("AAAAAAA" + erase));
            Show(8);
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Wrap", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "Run", "AAA$", true, false, new(null, 0x00FF00, null, null))]));
            var publication = highlight.UpdateAsync();
            if (!done.Wait(TimeSpan.FromSeconds(3)))
                throw new InvalidOperationException("The widened logical line did not finish matching.");
            if (!inFlight)
            {
                await publication;
                CheckColor();
            }
            Show(3);
            await publication;
            CheckColor();
            Show(8);
            CheckColor();
            clock.Advance(100);
            await highlight.UpdateAsync();
            if (evaluations != 1) throw new InvalidOperationException("Reflow repeated a valid logical line evaluation.");
            terminal.Resize(3, 6);
            DisplayHighlightText("\u001b[3;1HX", terminal, highlight, window, pane);
            if (highlight.CaptureAiRow(1) is not null)
                throw new InvalidOperationException("Writing into the restored continuation retained a stale result.");
            CheckHighlightedCells(pane, Colors.Lime, []);
        }
        finally { highlight.Detach(); window.Close(); terminal.ReleaseNativeState(); }

        void Show(int columns)
        {
            terminal.Resize(columns, 6);
            var snapshot = terminal.GetRows();
            pane.UpdateSnapshotPosition(snapshot);
            highlight.SetSnapshot(snapshot);
            window.UpdateLayout();
        }

        void CheckColor()
        {
            window.UpdateLayout();
            var snapshot = pane.Snapshot!;
            int count = snapshot.Columns == 3 ? 3 : 1;
            if (snapshot.TextRowCount != count || string.Concat(snapshot) != text)
                throw new InvalidOperationException($"Unexpected layout at {snapshot.Columns} columns: {string.Join("|", snapshot)}.");
            for (int row = 0; row < count; row++)
            {
                int offset = snapshot[row].IndexOf("AAA", StringComparison.Ordinal);
                if (highlight.CaptureAiRow(row + 1) is not { } result ||
                    (offset < 0 ? result.Spans.Length != 0 :
                        result.Spans.Span is not [var span] || span.Start != offset || span.End != offset + 3))
                    throw new InvalidOperationException($"Lost '{text}' at {snapshot.Columns} columns, row {row}, inFlight={inFlight}.");
            }
            int start = text.IndexOf("AAA", StringComparison.Ordinal);
            CheckHighlightedCells(pane, Colors.Lime, start < 0 ? [] : [(start / snapshot.Columns, start % snapshot.Columns)], span: 3);
        }
    }

    private static async Task CheckSharedHighlightPublicationAsync(bool keepVisible)
    {
        var first = new TerminalSurface();
        var second = new TerminalSurface();
        var clock = new HistoryClock();
        var state = new TerminalHighlightState();
        int evaluations = 0;
        using var done = new ManualResetEventSlim();
        var highlight = new TerminalHighlightView(first.Dispatcher, state, clock)
        {
            EvaluationStarted = (_, row) => { if (row == 0) Interlocked.Increment(ref evaluations); },
            EvaluationFinished = done.Set
        };
        var terminal = new TerminalOutput(columns: 40, retainedRowLimit: 400, screenRows: 400);
        var window = new Window { ShowActivated = false, Width = 950, Height = 215,
            Content = new UniformGrid { Columns = 2, Children = { first.Scroller, second.Scroller } } };
        try
        {
            window.Show();
            terminal.Receive(TerminalReceiveSource.Data, "ERROR\u001b[400;1Hend"u8);
            var snapshot = terminal.GetRows();
            foreach (var pane in new[] { first, second })
            {
                pane.UpdateSnapshotPosition(snapshot);
                highlight.Attach(pane);
            }
            window.UpdateLayout();
            first.ScrollToRow(0);
            second.ScrollToRow(0);
            window.UpdateLayout();
            highlight.SetSnapshot(snapshot);
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Sharing", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "Error", "ERROR", true, false, new(null, 0x00FF00, null, null))]));
            second.SetPresentationEnabled(false);
            if (keepVisible) second.SetPresentationEnabled(true);
            var publication = highlight.UpdateAsync();
            if (!done.Wait(TimeSpan.FromSeconds(3)))
                throw new InvalidOperationException("The first shared line did not finish matching.");
            first.ScrollToEnd();
            window.UpdateLayout();
            if (!keepVisible)
            {
                first.ScrollToRow(0);
                window.UpdateLayout();
            }
            await publication;
            if (!keepVisible)
            {
                clock.Advance(99);
                await highlight.UpdateAsync();
                if (highlight.CaptureAiRow(1) is not null || evaluations != 1)
                    throw new InvalidOperationException("An unpublished result returned after leaving every pane's prefetch range.");
                CheckHighlightedCells(first, Colors.Lime, []);
                clock.Advance(1);
                await highlight.UpdateAsync();
                if (highlight.CaptureAiRow(1) is not { Spans.Length: 1 } || evaluations != 2)
                    throw new InvalidOperationException("A returning line was not evaluated again at its new deadline.");
                return;
            }
            if (highlight.CaptureAiRow(1) is not { Spans.Length: 1 })
                throw new InvalidOperationException("Moving the evaluating pane dropped a completed match in its waiting neighbor.");
            clock.Advance(100);
            await highlight.UpdateAsync();
            await highlight.UpdateAsync();
            if (evaluations != 1)
                throw new InvalidOperationException("The waiting pane repeated an already completed evaluation.");
        }
        finally { highlight.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private static async Task CheckLimitedLineSharingAsync()
    {
        var panes = new[] { new TerminalSurface(), new TerminalSurface() };
        var state = new TerminalHighlightState();
        int attempts = 0;
        var highlight = new TerminalHighlightView(panes[0].Dispatcher, state)
        {
            EvaluationStarted = (_, row) => { if (row == 0) Interlocked.Increment(ref attempts); }
        };
        var terminal = new TerminalOutput(columns: 200, retainedRowLimit: 100, screenRows: 80);
        var window = new Window { ShowActivated = false, Width = 850, Height = 225,
            Content = new UniformGrid { Columns = 2, Children = { panes[0].Scroller, panes[1].Scroller } } };
        var rule = new TerminalHighlightRule(Guid.NewGuid(), "Dense", "A", true, false, new(0xFF0000, null, null, null));
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        try
        {
            window.Show();
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(new string('A', 4097) + "END\r\n" +
                string.Join("\r\n", Enumerable.Repeat("other", 20))));
            var snapshot = terminal.GetRows();
            foreach (var pane in panes)
            {
                pane.UpdateSnapshotPosition(snapshot);
                highlight.Attach(pane);
            }
            window.UpdateLayout();
            highlight.SetSnapshot(snapshot);
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Dense", true,
                [rule, rule with { Id = Guid.NewGuid(), Name = "End", Pattern = "END" }]));
            while (highlight.IsHighlighting) await Task.Delay(15, deadline.Token);
            foreach (var pane in panes) pane.ScrollToRow(14);
            window.UpdateLayout();
            while (highlight.IsHighlighting) await Task.Delay(15, deadline.Token);
            if (attempts != 1 || highlight.CaptureAiRow(21) is not null)
                throw new InvalidOperationException($"Expected one limited evaluation across prefetch and visible panes, got {attempts}.");
            state.Suspend([rule.Id]);
            while (highlight.IsHighlighting) await Task.Delay(15, deadline.Token);
            if (attempts != 2 || highlight.CaptureAiRow(21) is not { Spans.Length: 1 })
                throw new InvalidOperationException("A suspension did not make the limited line eligible again.");
        }
        finally { highlight.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private static async Task CheckHighlightPrefetchTimeoutAsync()
    {
        var pane = new TerminalSurface();
        var state = new TerminalHighlightState();
        int warnings = 0, timeouts = 0;
        state.Changed += reason => { if (reason == HighlightChange.Suspension) warnings++; };
        var highlight = new TerminalHighlightView(pane.Dispatcher, state)
        {
            RuleTimedOut = _ => Interlocked.Increment(ref timeouts)
        };
        var terminal = new TerminalOutput(columns: 200, retainedRowLimit: 100, screenRows: 80);
        var window = new Window { ShowActivated = false, Width = 580, Height = 210, Content = pane.Scroller };
        var rule = new TerminalHighlightRule(Guid.NewGuid(), "Timeout", "^(a+)+$", true, false, new(0xFF0000, null, null, null));
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        try
        {
            window.Show();
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(new string('a', 2000) + "!\r\n" +
                string.Join("\r\n", Enumerable.Repeat("safe", 20))));
            var snapshot = terminal.GetRows();
            pane.UpdateSnapshotPosition(snapshot);
            window.UpdateLayout();
            if (pane.VisibleRows().First <= 10)
                throw new InvalidOperationException("Expected an entire timeout line above the pane.");
            highlight.Attach(pane);
            highlight.SetSnapshot(snapshot);
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Timeout", true, [rule]));
            while (highlight.IsHighlighting) await Task.Delay(15, deadline.Token);
            if (timeouts != 1 || state.Suspended.Count != 0 || warnings != 0 || highlight.CaptureAiRow(1) is not null)
                throw new InvalidOperationException("Prefetch must skip a timed-out line without suspending its rule.");
            pane.ScrollToRow(0);
            window.UpdateLayout();
            while (highlight.IsHighlighting) await Task.Delay(15, deadline.Token);
            if (timeouts != 2 || warnings != 1 || !state.Suspended.Contains(rule.Id))
                throw new InvalidOperationException("The first visible timeout did not suspend its rule exactly once.");
        }
        finally { highlight.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private static async Task CheckDeferredHighlightDrawingAsync()
    {
        var pane = new TerminalSurface();
        var state = new TerminalHighlightState();
        var clock = new HistoryClock();
        bool advanced = false;
        var highlight = new TerminalHighlightView(pane.Dispatcher, state, clock)
        {
            PrefetchStarted = (_, _) =>
            {
                if (advanced) return;
                clock.Advance(500);
                advanced = true;
            }
        };
        var terminal = new TerminalOutput(columns: 1024, retainedRowLimit: 100, screenRows: 100);
        var window = new Window { ShowActivated = false, Width = 580, Height = 210, Content = pane.Scroller };
        try
        {
            window.Show();
            highlight.Attach(pane);
            DisplayHighlightText("\u001b[100;1H" + new string('A', 1024), terminal, highlight, window, pane);
            var quota = ApplicationResources.SearchCache;
            // Let the last visible line match but defer its projection until
            // the 500 ms retry, which falls during an offscreen-only slice.
            using (quota.Reserve(quota.Available - 1024 * 1024))
            {
                state.SetRules(new HighlightSet(Guid.NewGuid(), "Deferred", true, Enumerable.Range(1, 4).Select(i =>
                    new TerminalHighlightRule(Guid.NewGuid(), $"A{i}", "A", true, false, new(null, 0x00FF00, null, null))).ToArray()));
                await highlight.UpdateAsync();
                window.UpdateLayout();
                if (highlight.CaptureAiRow(100) is not null)
                    throw new InvalidOperationException("Expected memory pressure to defer the visible projection.");
            }
            await highlight.UpdateAsync();
            window.UpdateLayout();
            if (!advanced || highlight.CaptureAiRow(100) is not { Spans.Length: 4096 })
                throw new InvalidOperationException("The completed prefetch did not retry the deferred projection.");
            CheckHighlightedCells(pane, Colors.Lime, [(99, 0)], span: 1024);
        }
        finally { highlight.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private static async Task CheckDenseHighlightPriorityAsync()
    {
        var history = new TerminalSurface();
        var live = new TerminalSurface();
        var background = new TerminalHighlightState();
        var visible = new TerminalHighlightState();
        int limitedAttempts = 0;
        var prefetch = new TerminalHighlightView(history.Dispatcher, background)
        {
            EvaluationStarted = (_, first) => { if (first == 0) Interlocked.Increment(ref limitedAttempts); }
        };
        var foreground = new TerminalHighlightView(live.Dispatcher, visible);
        var older = new TerminalOutput(columns: 160, retainedRowLimit: 100, screenRows: 100);
        var newer = new TerminalOutput(columns: 1024, retainedRowLimit: 100, screenRows: 8);
        var window = new Window { ShowActivated = false, Width = 950, Height = 245,
            Content = new UniformGrid { Columns = 2, Children = { history.Scroller, live.Scroller } } };
        var rule = new TerminalHighlightRule(Guid.NewGuid(), "A", "A", true, false, new(0xFF0000, null, null, null));
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        try
        {
            window.Show();
            prefetch.Attach(history);
            foreground.Attach(live);
            // The first 26 rows form a single line exceeding the match
            // limit. The remaining 54 rows hold reclaimable dense colors.
            DisplayHighlightText(new string('A', 4097) + "\r\n" +
                string.Join("\r\n", Enumerable.Repeat(new string('A', 128), 54)), older, prefetch, window, history);
            DisplayHighlightText(new string('A', 1024), newer, foreground, window, live);
            background.SetRules(new HighlightSet(Guid.NewGuid(), "Prefetched", true, [rule]));
            while (prefetch.IsHighlighting) await Task.Delay(15, deadline.Token);
            if (limitedAttempts != 1 || prefetch.CaptureAiRow(35) is not { Spans.Length: 128 })
                throw new InvalidOperationException("The dense history fixture did not populate its prefetch range.");
            var quota = ApplicationResources.SearchCache;
            using (quota.Reserve(quota.Available - 1024 * 1024))
            {
                visible.SetRules(new HighlightSet(Guid.NewGuid(), "Visible", true,
                    Enumerable.Range(1, 4).Select(i => rule with { Id = Guid.NewGuid(), Name = $"A{i}" }).ToArray()));
                await foreground.UpdateAsync();
                if (foreground.CaptureAiRow(1) is not { Spans.Length: 4096 } ||
                    prefetch.CaptureAiRow(80) is not { Spans.Length: 128 } || prefetch.CaptureAiRow(35) is not null)
                    throw new InvalidOperationException("Expected to reclaim speculative colors for a visible 4,096-match line.");
            }
            history.ScrollToRow(14);
            window.UpdateLayout();
            while (prefetch.IsHighlighting) await Task.Delay(15, deadline.Token);
            if (limitedAttempts != 1 || prefetch.CaptureAiRow(15) is not null)
                throw new InvalidOperationException($"Reclaiming prefetch colors caused {limitedAttempts} attempts on a limited line.");
        }
        finally
        {
            prefetch.Detach();
            foreground.Detach();
            window.Close();
            older.ReleaseNativeState();
            newer.ReleaseNativeState();
        }
    }

    private static async Task CheckWrappedPrefetchOrderAsync(bool wrapsAbove)
    {
        var pane = new TerminalSurface();
        var state = new TerminalHighlightState();
        var prefetched = new List<int>();
        var view = new TerminalHighlightView(pane.Dispatcher, state, new HistoryClock())
        {
            PrefetchStarted = (_, row) => prefetched.Add(row)
        };
        var terminal = new TerminalOutput(columns: 8, retainedRowLimit: 512, screenRows: 512);
        var window = new Window { ShowActivated = false, Width = 510, Height = 270, Content = pane.Scroller };
        try
        {
            window.Show();
            DisplayHighlightText("\u001b[512;1HX", terminal, view, window, pane);
            pane.ScrollToRow(240);
            window.UpdateLayout();
            var (first, end) = pane.VisibleRows();
            int distance = 10 * pane.PageRowCount;
            // One visible fragment covers all but the farthest row on its side.
            // A nearby line on the opposite side is also wrapped.
            int visible = wrapsAbove ? first - distance + 1 : end - 1;
            int nearby = wrapsAbove ? end : first - distance + 2;
            int next = wrapsAbove ? end + distance - 2 : first - distance + 1;
            int distant = wrapsAbove ? first - distance : end + distance - 1;
            DisplayHighlightText($"\u001b[{visible + 1};1H" + new string('A', 8 * distance) +
                $"\u001b[{nearby + 1};1H" + new string('B', 8 * (distance - 2)), terminal, view, window, pane);
            if (pane.VisibleRows() != (first, end) || first != 240 || distance < 4 || end + distance >= 512)
                throw new InvalidOperationException("Expected an unchanged viewport with ten pages on both sides.");
            view.Attach(pane);
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Nearby", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "Runs", "[AB]+", true, false, new(0x00FF00, null, null, null))]));
            await view.UpdateAsync();
            if (view.CaptureAiRow(visible + 1) is not { Spans.Length: 1 } ||
                view.CaptureAiRow(visible + distance) is not { Spans.Length: 1 } || prefetched.Count != 0)
                throw new InvalidOperationException("Expected the full visible line before prefetch.");
            await view.UpdateAsync();
            if (prefetched.Count != 4 || prefetched[0] != nearby || prefetched[1] != next ||
                !prefetched.Contains(distant) || view.CaptureAiRow(nearby + distance - 2) is not { Spans.Length: 1 })
                throw new InvalidOperationException($"Expected prefetch at {nearby}, {next} before {distant}, got {string.Join(", ", prefetched)}.");
        }
        finally { view.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private static async Task CheckHighlightPrefetchAsync()
    {
        var pane = new TerminalSurface();
        var state = new TerminalHighlightState();
        var starts = new List<int>();
        var highlight = new TerminalHighlightView(pane.Dispatcher, state)
        {
            EvaluationStarted = (_, row) => starts.Add(row)
        };
        var terminal = new TerminalOutput(columns: 40, retainedRowLimit: 400, screenRows: 400);
        var window = new Window { ShowActivated = false, Width = 580, Height = 205, Content = pane.Scroller };
        try
        {
            window.Show();
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(
                string.Join("\r\n", Enumerable.Range(0, 400).Select(i => i == 198 ? "other" : $"ERROR {i}"))));
            var snapshot = terminal.GetRows();
            pane.UpdateSnapshotPosition(snapshot);
            window.UpdateLayout();
            pane.ScrollToRow(200);
            window.UpdateLayout();
            var (first, end) = pane.VisibleRows();
            int distance = 10 * pane.PageRowCount;
            if (first != 200 || first <= distance || end + distance >= 400)
                throw new InvalidOperationException("Expected room for ten full pages in both directions.");
            highlight.Attach(pane);
            highlight.SetSnapshot(snapshot);
            state.SetRules(new HighlightSet(Guid.NewGuid(), "Prefetch", true,
                [new TerminalHighlightRule(Guid.NewGuid(), "Error", "ERROR", true, false, new(0xFF0000, null, null, null))]));
            long until = Environment.TickCount64 + 2000;
            while ((highlight.CaptureAiRow(first - distance + 1) is null ||
                highlight.CaptureAiRow(end + distance) is null) && Environment.TickCount64 < until)
                await Task.Delay(15);
            if (highlight.CaptureAiRow(first - distance + 1) is not { Spans.Length: 1 } ||
                highlight.CaptureAiRow(end + distance) is not { Spans.Length: 1 } ||
                highlight.CaptureAiRow(199) is not { Spans.Length: 0 })
                throw new InvalidOperationException("Ten pages of completed results were not available above and below the pane.");
            if (highlight.CaptureAiRow(first - distance) is not null || highlight.CaptureAiRow(end + distance + 1) is not null ||
                starts.Count != end - first + 2 * distance || !starts.Take(end - first).All(row => row >= first && row < end))
                throw new InvalidOperationException("Prefetch crossed a boundary, repeated matching or preceded visible work.");
            pane.ScrollToRow(first - distance);
            window.UpdateLayout();
            if (highlight.CaptureAiRow(first - distance + 1) is not { Spans.Length: 1 } ||
                highlight.CaptureAiRow(end + distance) is not null)
                throw new InvalidOperationException("Moving into a prefetched page lost its color or kept a distant result.");

            // A different tab must still be able to match its visible rows
            // when speculative results occupy the last available workspace.
            var other = new TerminalSurface();
            var otherState = new TerminalHighlightState();
            var otherView = new TerminalHighlightView(other.Dispatcher, otherState);
            var otherWindow = new Window { Content = other.Scroller, Width = 550, Height = 180, ShowActivated = false };
            try
            {
                otherWindow.Show();
                other.UpdateSnapshotPosition(snapshot);
                otherWindow.UpdateLayout();
                otherView.Attach(other);
                otherView.SetSnapshot(snapshot);
                var quota = ApplicationResources.SearchCache;
                using var held = quota.Reserve(quota.Available - 780_000);
                otherState.SetRules(new HighlightSet(Guid.NewGuid(), "Priority", true,
                    [new TerminalHighlightRule(Guid.NewGuid(), "Error", "ERROR", true, false, new(0xFF0000, null, null, null))]));
                await otherView.UpdateAsync();
                if (otherView.CaptureAiRow(400) is not { Spans.Length: 1 } ||
                    highlight.CaptureAiRow(first - distance + 1) is not { Spans.Length: 1 })
                    throw new InvalidOperationException("Prefetch displaced visible matching in another tab.");
            }
            finally { otherView.Detach(); otherWindow.Close(); }
        }
        finally { highlight.Detach(); window.Close(); terminal.ReleaseNativeState(); }
    }

    private static async Task HighlightWaitsForIdleOrViewportChange()
    {
        await CheckReflowedHighlightRewriteAsync();
        await CheckCombiningMarkHighlightAsync();
        await CheckHighlightAcrossMarkBoundaryAsync();
        await CheckReflowedPrefetchAsync();
        await CheckDisconnectedHighlightZoomAsync();
        await CheckPaintOnlyHighlightDeadlineAsync();
        await CheckPaintOnlyScrollDeadlineAsync();
        await CheckWrappedPrefetchOrderAsync(wrapsAbove: true);
        await CheckWrappedPrefetchOrderAsync(wrapsAbove: false);
        await CheckHighlightDuringPrefetchAsync();
        await CheckSupersededPrefetchAsync();
        await CheckDeferredHighlightDrawingAsync();
        foreach (var transition in Enum.GetValues<PrefetchInterruption>())
            await CheckInterruptedHighlightPrefetchAsync(transition);
        await CheckHighlightPrefetchAsync();
        await CheckDenseHighlightPriorityAsync();
        await CheckHighlightPrefetchTimeoutAsync();
        await CheckLimitedLineSharingAsync();
        await CheckJoinedEmptyHighlightRowsAsync();
        foreach (bool inFlight in new[] { false, true })
        {
            await CheckEmptyHighlightWrapAsync("\u001b[2;1H\u001b[J", "AAA", inFlight);
            await CheckEmptyHighlightWrapAsync("\u001b[1;1H\u001b[2K\u001b[3;1H\u001b[J", "   AAA", inFlight);
            await CheckEmptyHighlightWrapAsync("\u001b[2J", "", inFlight);
        }
        await CheckSharedHighlightPublicationAsync(keepVisible: true);
        await CheckSharedHighlightPublicationAsync(keepVisible: false);
        await CheckWrappedPaneDeadlineAsync();
        await CheckPaneHighlightDelayAsync();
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
        var terminal = new TerminalOutput(columns: 40, retainedRowLimit: 512, screenRows: 8);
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
            using (quota.Reserve(quota.Available - 64))
            {
                long reserved = quota.Used;
                rules.SetRules(initial with { Rules = [initial.Rules[0], initial.Rules[1] with { Style = new(0x0000FF, null, null, null) }] });
                if (!CurrentErrorHasHighlight() || quota.Used != reserved)
                    throw new InvalidOperationException("Changing an unrelated style displaced a visible highlight under cache pressure.");
                rules.SetRules(initial);
            }
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(string.Concat(Enumerable.Repeat("history\r\n", 250))));
            for (int i = 0; i < 27; i++)
            {
                terminal.Receive(TerminalReceiveSource.Data, "next ERROR\r\n"u8);
                SetSnapshot();
                await Task.Delay(40);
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
            await WaitForHighlight();

            tab.SelectedItem = otherTab;
            window.UpdateLayout();
            await surface.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.Loaded);
            terminal.Receive(TerminalReceiveSource.Data, "switch ERROR\r\n"u8);
            SetSnapshot();
            tab.SelectedItem = terminalTab;
            window.UpdateLayout();
            await WaitForHighlight();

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
        const int rows = 350;
        var terminal = new TerminalOutput(columns: 40, retainedRowLimit: 512, screenRows: rows);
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
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(string.Join("\r\n", Enumerable.Repeat("ERROR", rows))));
            surface.SetPresentationEnabled(true);
            highlight.Attach(surface);
            ShowSnapshot();
            surface.ScrollToEnd();
            window.UpdateLayout();
            var visible = surface.VisibleRows();
            if (visible.First == 0 || visible.End != rows)
                throw new InvalidOperationException("The pressure fixture requires both visible and offscreen lines.");
            int count = visible.End - visible.First;
            rules.SetRules(new HighlightSet(Guid.NewGuid(), "Pressure", true, [matching, unrelated]));
            await WaitUntil(() => CurrentRows() == count && !highlight.IsHighlighting);
            var quota = ApplicationResources.SearchCache;
            using (quota.Reserve(quota.Available - 64))
            {
                await WithSearchWorkersHeldAsync(deadline.Token, () =>
                {
                    rules.Suspend([unrelated.Id]);
                    if (CurrentRows() != count)
                        throw new InvalidOperationException("An unrelated suspension discarded completed highlights.");
                    terminal.Receive(TerminalReceiveSource.Data, "\u001b[1;1HX"u8);
                    ShowSnapshot();
                    if (surface.VisibleRows() != visible || CurrentRows() != count)
                        throw new InvalidOperationException("An offscreen edit discarded completed highlights.");
                });

                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"\u001b[{rows};6H!"));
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
            if (highlight.CaptureAiRow(visible.First) is not { } kept || kept.Id != displaced)
                throw new InvalidOperationException("A row still within ten pages lost its AI highlight.");
            surface.Scroller.ScrollToTop();
            window.UpdateLayout();
            if (highlight.CaptureAiRow(visible.First) is not null)
                throw new InvalidOperationException("A row outside the prefetch range retained its AI highlight.");
            await Task.Delay(650, deadline.Token);
            if (highlight.CaptureAiRow(visible.First) is not null)
                throw new InvalidOperationException("Reading an offscreen row scheduled evaluation outside the viewport.");
            surface.ScrollToEnd();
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

    private enum HighlightTimeoutTransition { DetachPane, ResetSession, EditRules }

    private static async Task CheckHighlightTimeoutOwnershipAsync()
    {
        string text = new string('a', 12_000) + "!";
        var line = new TerminalSnapshot.Row(1, 1, 0, text, false, default, null, null, 0);
        var snapshot = new TerminalSnapshot([line], false, 0, 0, 80, 1, 0, false, TerminalCursorShape.Block, false, default);
        foreach (var transition in Enum.GetValues<HighlightTimeoutTransition>())
        {
            var dispatcher = Dispatcher.CurrentDispatcher;
            var state = new TerminalHighlightState();
            var view = new TerminalHighlightView(dispatcher, state);
            var pane = new TerminalSurface();
            var rule = new TerminalHighlightRule(Guid.NewGuid(), "Timeout fixture", "^(a+)+$", true, false, new(0xFF0000, null, null, null));
            var set = new HighlightSet(Guid.NewGuid(), "Timeout fixture", true, [rule]);
            int warnings = 0;
            state.Changed += change => { if (change == HighlightChange.Suspension) warnings++; };
            var window = new Window { ShowActivated = false, Width = 500, Height = 200, Content = pane.Scroller };
            window.Show();
            pane.UpdateSnapshotPosition(snapshot);
            window.UpdateLayout();
            view.Attach(pane);
            view.SetSnapshot(snapshot);
            state.SetRules(set);
            try
            {
                await BeforeWorkerPublicationAsync(dispatcher, view.UpdateAsync, () =>
                {
                    switch (transition)
                    {
                        case HighlightTimeoutTransition.DetachPane:
                            view.Detach(pane);
                            break;
                        case HighlightTimeoutTransition.ResetSession:
                            view.ResetForSession();
                            state.Resume();
                            state.SetRules(set);
                            break;
                        case HighlightTimeoutTransition.EditRules:
                            state.SetRules(set with { Rules = [rule with { Pattern = "safe" }] });
                            break;
                        default:
                            throw new InvalidOperationException($"Unhandled timeout transition: {transition}.");
                    }
                });
                bool sameSessionAndRules = transition == HighlightTimeoutTransition.DetachPane;
                if (state.Suspended.Contains(rule.Id) != sameSessionAndRules || warnings != (sameSessionAndRules ? 1 : 0))
                    throw new InvalidOperationException("A timeout did not follow the session and rule revision that owned it.");
            }
            finally
            {
                view.Detach();
                window.Close();
            }
        }
    }

    private static void Equal(string actual, string expected)
    {
        if (actual != expected) throw new InvalidOperationException($"Expected [{expected}], got [{actual}].");
    }
}
