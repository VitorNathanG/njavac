import static java.lang.String.format;

import java.io.ByteArrayOutputStream;
import java.io.PrintStream;
import java.nio.file.Path;
import java.util.Formatter;
import java.util.Objects;

public class VariableArityLibraryCalls {
    public static void main(String[] args) {
        Integer none = null;
        boolean yes = args.length == 0;
        System.out.println(String.format("%d %s %s", 1, "a", none));
        System.out.println(format("x") + format("%s", (Object) null));
        System.out.println(String.format("%s", new Object[] {"z"}));
        System.out.println(String.format("%s %s", yes ? 1 : "a", yes));
        System.out.println("%d-%d".formatted(1, 2L));
        System.out.println(String.join("-", "a", "b") + String.join(","));
        System.out.printf("%s %d%n", "printed", 3).println("same");
        System.out.println(new Formatter().format("%c", 'f'));
        System.out.println(Objects.hash(1, 2, 3) + Objects.hash());
        System.out.println(Path.of("a", "b", "c"));
        System.out.println(new ProcessBuilder("a", "b").command());
        PrintStream other = new PrintStream(new ByteArrayOutputStream());
        System.out.println(other.printf("a") == other);
    }
}
