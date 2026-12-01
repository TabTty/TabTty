using System.Windows.Automation;
using System.Windows.Controls;
using TabTty.App;

internal static partial class Program
{
    private static IEnumerable<TextBox> TransferPathEditors(FileTransferWindow window) =>
        FindControls<TextBox>(window).Where(field => AutomationProperties.GetName(field) == App.Text("TransferPath"));

    private static void CheckTransferNamePatterns()
    {
        Check("log", ["log"], ["app.log", "catalog", "Log"]);
        Check("log", ["LOG", "Log"], ["app.log"], ignoreCase: true);
        Check("*.log", ["app.log", ".hidden.log", ".log"], ["app.log.txt", "LOG"]);
        Check("*", [".env", ".git", "README"], []);
        Check("*log*", ["catalog", "app.log"], ["LOG", "text"]);
        Check("report[1-3].txt", ["report1.txt", "report3.txt"], ["report4.txt", "report12.txt"]);
        Check("[a-z]", ["b", "B"], ["é", "1"], ignoreCase: true);
        foreach (string members in new[] { "ρς", "ρ-ς" })
        {
            Check($"[{members}].log", ["Σ.log", "ς.log"], ["τ.log"], ignoreCase: true);
            Check($"[{members}].log", ["ς.log"], ["Σ.log"]);
            Check($"[!{members}].log", ["τ.log"], ["Σ.log", "ς.log"], ignoreCase: true);
            Check($"[^{members}].log", ["τ.log"], ["Σ.log", "ς.log"], ignoreCase: true);
        }
        Check("[!ab][^0-9]", ["cz", "C_"], ["az", "B_", "c0"], ignoreCase: true);
        Check("[]-]", ["]", "-"], ["a"]);
        Check("[a\\-z]", ["a", "-", "z"], ["b"]);
        Check("file?.txt", ["file1.txt", "file😀.txt"], ["file.txt", "file12.txt"]);
        Check("*a*b", ["aaaaab", "xaaxb"], ["abx", "xba"]);
        Check(@"file\*\?\[\\", [@"file*?[\"], ["filea"]);
        Check("report[", ["report["], ["report[1", "xreport["]);
        Check("*[abc", ["report[abc"], ["reporta"]);
        Check(@"report\", [@"report\"], ["report"]);
        Check(" report ", [" report "], ["report", " report"]);

        static void Check(string pattern, string[] matches, string[] misses, bool ignoreCase = false)
        {
            var filter = new TransferNamePattern(pattern, ignoreCase);
            foreach (string match in matches)
                if (!filter.Matches(match)) throw new InvalidOperationException($"'{pattern}' should match '{match}'.");
            foreach (string miss in misses)
                if (filter.Matches(miss)) throw new InvalidOperationException($"'{pattern}' should not match '{miss}'.");
        }
    }
}
