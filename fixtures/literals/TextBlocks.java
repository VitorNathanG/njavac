public class TextBlocks {
    static final String KEY = """
        key""";

    static void print(String name, String value) {
        System.out.print(name + ":");
        for (int i = 0; i < value.length(); i++) {
            System.out.print(" " + (int) value.charAt(i));
        }
        System.out.println();
    }

    public static void main(String[] args) {
        print("closing quotes indented less", """
            a
              b  

            c	
          """);
        print("closing quotes indented more", """
            a
                      
      
            b
                  """);
        print("closing quotes after the text", """
            a
           b  	""");
        print("nothing", """
            """);
        print("blank lines only", """


""");
        print("white space after the opening quotes", """ 	 
            a""");
        print("escaped white space", """
            \ta\s\s  
          \040b \040 
            """);
        print("escaped line terminators", """
            a\n   b\r
            c""");
        print("octal escapes", """
            \0 \47 \477 \78""");
        print("a backslash at the end of a line", """
            a\\
            b""");
        print("joined lines", """
            a  \
            b \
          \
            c
            """);
        print("a joined last line", """
             x
            \
          """);
        print("quotes", """
            "a" ""b"" \""" "\"" c\"""");
        print("Unicode escapes for the delimiters", \u0022""
            a\u0022\u0022\u0022);
        print("Unicode escapes for line terminators", """\u000a   a\u000d\u000a    b\u000d  c""");
        print("Unicode escapes for the indentation", """
\u0009a
\u0020b\u0020
 """);
        print("white space removed at both ends", """
\u000b\u001c\u001f\u1680\u2000\u2006a\u000b\u001c\u001f
\u2008\u200a\u2028\u2029\u205f\u3000b\u2003\u3000\u2028""");
        print("other spaces kept", """
  \u0085a\u0085
  \u00a0b\u00a0
  \u2007c\u2007
  \u202fd\u202f""");
        print("supplementary characters", """
             😀 a
            \\😀\t""");
        switch ("key") {
            case KEY:
                System.out.println("""
                    a constant""" + """
                     of two blocks""" + args.length);
        }
        System.out.println("""
            same
            """ == "same\n");
        Object none = """
            a receiver""".length() > 5 ? null : "";
        none.toString();
    }
}
