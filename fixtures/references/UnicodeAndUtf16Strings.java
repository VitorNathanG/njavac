public class UnicodeAndUtf16Strings {
    static final String MIXED_CONST = "A\0😀\uD800";

    static String id(String s) {
        return s;
    }

    public static void main(String[] args) {
        // Unicode escapes in keywords, identifiers, and operators.
        \u0069\u006e\u0074 \u0061 = 7 \u002b 1;
        System.out.println(a);

        // Escaped backslash feeding literal escapes vs raw backslash sequences.
        String escTab = "\u005ct";
        char escCharTab = '\u005ct';
        String escQuote = "\u005c"";
        String escSlash = "\u005c\u005c";
        String escThenThreeU = "\u005c\\\u0041";
        String escThenTwoU = "\u005c\\u0041";
        String twoBackslashesU = "\\u0041";
        String threeBackslashesU = "\\\u0041";
        String fourBackslashesU = "\\\\u0041";
        String multiU = "\uuuu0041";
        System.out.println(escTab == "\t");
        System.out.println((int) escCharTab);
        System.out.println(escQuote);
        System.out.println(escSlash);
        System.out.println(escThenThreeU);
        System.out.println(escThenTwoU);
        System.out.println(twoBackslashesU);
        System.out.println(threeBackslashesU);
        System.out.println(fourBackslashesU);
        System.out.println(multiU);

        // Form feed whitespace (both escaped and raw 0x0C) and escaped line terminators in comments.
        int\u000cff1 = 10;
        intff2 = 20;
        // line comment ended by escaped CRLF\u000d\u000a int afterEscComment = 30;
        /* block comment with UTF-8 café 😀 and escape \u0041 */
        System.out.println(ff1 + ff2 + afterEscComment);

        // Raw BMP and supplementary UTF-8 in strings and raw BMP char literals,
        // plus BMP units whose low bytes match ASCII LF/CR (U+010A, U+010D).
        // Non-ASCII U+010A does not terminate a line comment: \u010A +;
        String rawBmp = "café 中";
        String rawSupp = "😀🚀";
        System.out.println(rawBmp);
        System.out.println(rawSupp);
        System.out.println((int) 'é');
        System.out.println((int) '中');
        System.out.println("\u010A\u010D");
        System.out.println((int) '\u010A');
        System.out.println((int) '\u010D');

        // Unpaired surrogate char literals preserve exact UTF-16 code units.
        System.out.println((int) '\uD800');
        System.out.println((int) '\uDFFF');

        // Surrogate pairs equal raw supplementary UTF-8 at compile time and runtime.
        System.out.println("\uD83D\uDE00" == "😀");
        System.out.println(id("\uD83D\uDE00") == id("😀"));

        // NUL code unit equality at compile time and runtime.
        System.out.println("\0" == "\u0000");
        System.out.println("\0" == "");
        System.out.println(id("\0") == id("\u0000"));
        System.out.println(id("\0") == id(""));

        // Lone high, lone low, and reversed surrogates preserve exact UTF-16 code units.
        System.out.println("\uD800" == "\uD800");
        System.out.println("\uD800" != "\uD800");
        System.out.println("\uD800" == "\uFFFD");
        System.out.println("\uD800" != "\uFFFD");
        System.out.println("\uD800" == "\uD801");
        System.out.println("\uDC00" == "\uDC00");
        System.out.println("\uDC00" == "\uFFFD");
        System.out.println("\uDC00\uD800" == "\uDC00\uD800");
        System.out.println("\uDC00\uD800" == "\uD800\uDC00");
        System.out.println("\uDC00\uD800" != "\uD800\uDC00");

        System.out.println(id("\uD800") == id("\uD800"));
        System.out.println(id("\uD800") == id("\uFFFD"));
        System.out.println(id("\uD800") != id("\uD801"));
        System.out.println(id("\uDC00") == id("\uDC00"));
        System.out.println(id("\uDC00") != id("\uFFFD"));
        System.out.println(id("\uDC00\uD800") == id("\uDC00\uD800"));
        System.out.println(id("\uDC00\uD800") != id("\uD800\uDC00"));

        // ConstantValue String field with NUL, supplementary UTF-8, and lone surrogate.
        System.out.println(MIXED_CONST == "A\0\uD83D\uDE00\uD800");
        System.out.println(MIXED_CONST == "A\0😀\uFFFD");
        System.out.println(MIXED_CONST != "A\0😀\uFFFD");
        System.out.println(id(MIXED_CONST) == id("A\0\uD83D\uDE00\uD800"));
        System.out.println(id(MIXED_CONST) != id("A\0😀\uFFFD"));
    }
}
