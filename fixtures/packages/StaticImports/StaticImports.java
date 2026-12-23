import static java.lang.Integer.MIN_VALUE;
import static java.lang.Integer.parseInt;
import static java.lang.Long.parseLong;
import static java.lang.Math.*;
import static java.lang.System.out;
import static java.sql.Types.*;
import static members.Counter.*;
import static members.Names.BASE;
import static members.Names.join;
import static members.deep.Names.*;

public class StaticImports {
    static final int SUM = BASE * 2 + INTEGER;
    static final String TITLE = PREFIX + SUM;
    static final char SMALL = BASE;
    static int count = 100;
    static int first = total + 1;

    static String kind(int value) {
        switch (value) {
            case BASE:
                return "base";
            case INTEGER:
                return "integer";
            case MIN_VALUE:
                return "smallest";
            default:
                return "other";
        }
    }

    static int abs(int value, int unused) {
        return value;
    }

    static void fields() {
        out.println(total);
        total = 5;
        total += 2;
        total++;
        (total) *= 2;
        out.println(total-- + total);
        out.println(members.Counter.total);
        // The field of this class, not that of `Counter`.
        out.println(count);
        history[1] = history[0] + total;
        out.println(history[1] + history.length);
        last = new members.Counter();
        out.println(last.value + last.next().value);
    }

    static void methods() {
        out.println(max(3, 4) + min(2.5, 1));
        out.println(parseInt("12") + parseLong("30"));
        out.println(join("a", "b"));
        out.println(join("a", 'b'));
        out.println(join("a"));
        out.println(abs(-7, 0));
        out.println(add(add(1, 2), add(3L, 4)));
    }

    public static void main(String[] args) {
        out.println(first);
        fields();
        methods();
        out.println(SUM);
        out.println(TITLE);
        out.println(kind(10) + kind(4) + kind(1 << 31) + kind(0));
        out.println((int) SMALL + round(PI));
        // Constants do not initialize their class.
        out.println(SILENT);
        out.println(LOUD);
        new members.Failing().run();
    }
}
