import java.lang.Character.UnicodeBlock;
import java.util.Map.*;
import java.util.Locale.Category;
import java.util.stream.*;
import static java.lang.Character.UnicodeBlock.BASIC_LATIN;
import static java.lang.Thread.State;
import static java.util.HashMap.*;
import static java.util.concurrent.TimeUnit.*;

public class MemberClasses {
    static final Thread.State FIRST = Thread.State.NEW;
    static State[] states = {State.RUNNABLE, java.lang.Thread.State.BLOCKED};
    static final int KIND = java.lang.invoke.MethodHandles.Lookup.PUBLIC + 1;

    static String describe(State state) {
        return "state " + state.name() + " " + state.ordinal();
    }

    static String describe(Object other) {
        return "other " + other;
    }

    static int kind(int value) {
        switch (value) {
            case java.lang.invoke.MethodHandles.Lookup.PUBLIC:
                return 10;
            case KIND:
                return 20;
            default:
                return 30;
        }
    }

    // The class inherits the entry of the interface.
    static java.util.Map.Entry same(java.util.HashMap.Entry entry, Entry other, SimpleEntry simple) {
        java.util.Map.Entry result = entry;
        if (result == null) {
            result = simple;
        }
        return result == null ? other : result;
    }

    // The parameter obscures the class in an expression, but not in a type.
    static int obscured(String Thread) {
        Thread.State state = null;
        return Thread.length() + (state == null ? 1 : 0);
    }

    public static void main(String[] args) {
        Object plain = states[0];
        System.out.println(describe(FIRST) + ", " + describe(states[1]) + ", " + describe(plain));
        System.out.println(describe(new Thread().getState()));
        System.out.println(State.valueOf("WAITING").ordinal() - Thread.State.NEW.ordinal());
        System.out.println(kind(1) + kind(2) + kind(3));
        System.out.println(BASIC_LATIN == UnicodeBlock.of('a'));
        System.out.println(Character.UnicodeBlock.forName("Greek"));
        System.out.println(java.util.Locale.Category.DISPLAY + " " + Category.FORMAT);
        System.out.println(Collector.Characteristics.UNORDERED + " " + SECONDS.toMillis(2L));
        System.out.println(same(null, null, null));
        System.out.println(obscured("four"));
        StringBuilder text = new StringBuilder();
        text.append(new java.util.Locale.Builder().setLanguage("pt").setRegion("BR").build());
        System.out.println(text);
        State[][] made = new State[2][3];
        System.out.println(made[1].length);
    }
}
