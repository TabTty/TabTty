using System.Text;

namespace TabTty.App;

internal sealed class TransferNamePattern
{
    private readonly Token[] tokens;
    private readonly bool ignoreCase;

    public TransferNamePattern(string pattern, bool ignoreCase)
    {
        this.ignoreCase = ignoreCase;
        var parsed = new List<Token>();
        bool canReadSet = true;
        int position = 0;
        while (position < pattern.Length)
        {
            int character = ReadCharacter(pattern, ref position);
            switch (character)
            {
                case '*':
                    if (parsed.Count == 0 || parsed[^1].Kind != TokenKind.Star) parsed.Add(new(TokenKind.Star));
                    break;
                case '?':
                    parsed.Add(new(TokenKind.Any));
                    break;
                case '[' when canReadSet:
                    canReadSet = TryReadSet(pattern, ref position, out var set);
                    parsed.Add(canReadSet ? set : new(TokenKind.Literal, character));
                    break;
                default:
                    if (character == '\\' && position < pattern.Length) character = ReadCharacter(pattern, ref position);
                    parsed.Add(new(TokenKind.Literal, character));
                    break;
            }
        }
        tokens = parsed.ToArray();
    }

    public bool Matches(string name)
    {
        int position = 0, tokenIndex = 0, afterStar = -1, retryPosition = 0;
        while (position < name.Length)
        {
            if (tokenIndex < tokens.Length && tokens[tokenIndex].Kind == TokenKind.Star)
            {
                afterStar = ++tokenIndex;
                retryPosition = position;
                if (afterStar == tokens.Length) return true;
                continue;
            }

            int character = ReadCharacter(name, ref position);
            if (tokenIndex < tokens.Length && Matches(tokens[tokenIndex], character))
            {
                tokenIndex++;
                continue;
            }

            if (afterStar < 0) return false;
            // Give the most recent star one more character and retry its suffix.
            ReadCharacter(name, ref retryPosition);
            position = retryPosition;
            tokenIndex = afterStar;
        }

        return tokenIndex == tokens.Length || tokenIndex == tokens.Length - 1 && tokens[tokenIndex].Kind == TokenKind.Star;
    }

    private bool Matches(Token token, int value)
    {
        if (token.Kind == TokenKind.Any) return true;
        if (token.Kind == TokenKind.Literal)
            return value == token.Character || ignoreCase && Upper(value) == Upper(token.Character);

        int upper = ignoreCase ? Upper(value) : value;
        int lower = ignoreCase && Rune.TryCreate(value, out Rune rune) ? Rune.ToLowerInvariant(rune).Value : value;
        foreach (var range in token.Ranges!)
        {
            if (range.Start == range.End && ignoreCase && upper == Upper(range.Start) ||
                range.Contains(value) || range.Contains(upper) || range.Contains(lower)) return !token.Negated;
        }
        return token.Negated;
    }

    private static bool TryReadSet(string pattern, ref int position, out Token set)
    {
        int cursor = position;
        bool negated = cursor < pattern.Length && pattern[cursor] is '!' or '^';
        if (negated) cursor++;
        var ranges = new List<Range>();
        while (cursor < pattern.Length)
        {
            if (pattern[cursor] == ']' && ranges.Count > 0)
            {
                position = cursor + 1;
                set = new(TokenKind.Set, Ranges: ranges.ToArray(), Negated: negated);
                return true;
            }

            int start = ReadSetCharacter(pattern, ref cursor);
            int end = start;
            if (cursor + 1 < pattern.Length && pattern[cursor] == '-' && pattern[cursor + 1] != ']')
            {
                cursor++;
                end = ReadSetCharacter(pattern, ref cursor);
            }
            ranges.Add(new(start, end));
        }
        set = default;
        return false;
    }

    private static int ReadSetCharacter(string pattern, ref int position)
    {
        if (pattern[position] == '\\' && position + 1 < pattern.Length) position++;
        return ReadCharacter(pattern, ref position);
    }

    private static int ReadCharacter(string text, ref int position)
    {
        char first = text[position++];
        return char.IsHighSurrogate(first) && position < text.Length && char.IsLowSurrogate(text[position])
            ? char.ConvertToUtf32(first, text[position++]) : first;
    }

    private static int Upper(int value) => Rune.TryCreate(value, out Rune rune) ? Rune.ToUpperInvariant(rune).Value : value;

    private enum TokenKind { Literal, Star, Any, Set }

    private readonly record struct Range(int Start, int End)
    {
        public bool Contains(int character) => character >= Start && character <= End;
    }

    private readonly record struct Token(TokenKind Kind, int Character = 0, Range[]? Ranges = null, bool Negated = false);
}
