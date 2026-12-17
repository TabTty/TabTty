using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text.Json;

[assembly: DefaultDllImportSearchPaths(DllImportSearchPath.System32)]

namespace TabTty.Core;

internal static class NativeDependencies
{
    private const DllImportSearchPath LocalSearch =
        DllImportSearchPath.UseDllDirectoryForDependencies | DllImportSearchPath.System32;
    private static readonly Lazy<nint> Terminal = new(LoadTerminal);

#pragma warning disable CA2255 // Resolve app-local native dependencies before any import.
    [ModuleInitializer]
    internal static void Initialize() => NativeLibrary.SetDllImportResolver(typeof(NativeDependencies).Assembly,
        (name, assembly, _) => name switch
        {
            "tabtty_terminal" => Terminal.Value,
            "libcrypto-3-x64.dll" or "TabTty.Native.dll" =>
                NativeLibrary.Load(Path.Combine(AppContext.BaseDirectory, name), assembly, LocalSearch),
            _ => 0,
        });
#pragma warning restore CA2255

    internal static void EnsureTerminalLoaded() => _ = Terminal.Value;

    private static nint LoadTerminal()
    {
        NativeTerminalCore.VerifyLayout();
        var assembly = typeof(NativeDependencies).Assembly;
        string path = Path.Combine(AppContext.BaseDirectory, "tabtty_terminal.dll");
        try
        {
            using var stream = assembly.GetManifestResourceStream("TabTty.Terminal.Build")
                ?? throw new TerminalEngineException();
            using var record = JsonDocument.Parse(stream, new JsonDocumentOptions { AllowDuplicateProperties = false });
            // Deny writes and replacement until the loader has mapped this exact file.
            using var library = File.OpenRead(path);
            if (record.RootElement.ValueKind != JsonValueKind.Object ||
                !record.RootElement.TryGetProperty("librarySha256", out var expected) ||
                expected.ValueKind != JsonValueKind.String ||
                !string.Equals(Convert.ToHexString(SHA256.HashData(library)), expected.GetString(),
                    StringComparison.OrdinalIgnoreCase))
                throw new TerminalEngineException();
            return NativeLibrary.Load(path, assembly, LocalSearch);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or JsonException or
            DllNotFoundException or BadImageFormatException)
        {
            throw new TerminalEngineException(error);
        }
    }
}
