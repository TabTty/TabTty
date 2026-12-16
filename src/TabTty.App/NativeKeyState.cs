using System.Windows;
using System.Windows.Interop;

namespace TabTty.App;

internal static class NativeKeyState
{
    [ThreadStatic] private static bool keypadEnter;
    public static bool KeypadEnter => keypadEnter;

    public static void Attach(Window window)
    {
        window.SourceInitialized += (_, _) =>
        {
            // WPF may dispatch KeyDown during preprocessing, before the HWND hook.
            nint handle = new WindowInteropHelper(window).Handle;
            void Observe(ref MSG message, ref bool handled)
            {
                if (message.hwnd == handle && message.message is 0x0100 or 0x0104)
                    keypadEnter = message.wParam == 13 && ((long)message.lParam & 0x01000000) != 0;
            }
            ComponentDispatcher.ThreadFilterMessage += Observe;
            window.Closed += (_, _) => ComponentDispatcher.ThreadFilterMessage -= Observe;
        };
    }

}
