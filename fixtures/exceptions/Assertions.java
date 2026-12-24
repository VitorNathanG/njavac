import java.io.ObjectStreamClass;
import java.io.Serializable;

class AssertionLog {
    static boolean hit(String name, boolean result) {
        System.out.println("hit " + name);
        return result;
    }
}

class EnabledAssertions {
    static {
        assert AssertionLog.hit("static initializer", true);
    }

    int value;

    {
        assert AssertionLog.hit("instance initializer", true) : "unused";
    }

    static void message(int kind) {
        boolean flag = kind > 100;
        byte small = 1;
        short middle = 2;
        long large = 5L;
        char[] text = {'a', 'b'};
        switch (kind) {
            case 0:
                assert flag;
            case 1:
                assert flag : flag;
            case 2:
                assert flag : small;
            case 3:
                assert flag : middle;
            case 4:
                assert flag : 'c';
            case 5:
                assert flag : kind;
            case 6:
                assert flag : large;
            case 7:
                assert flag : 1.5f;
            case 8:
                assert flag : 2.5;
            case 9:
                assert flag : "text " + kind;
            case 10:
                assert flag : null;
            case 11:
                assert flag : text.length == 2 ? "array" : null;
            default:
                assert flag : new IllegalStateException("cause");
        }
    }

    static int constants(int kind) {
        assert true : AssertionLog.hit("never", true);
        assert AssertionLog.hit("left", false) || true;
        if (kind == 0) {
            assert false;
        }
        if (kind == 1) {
            assert AssertionLog.hit("right", true) && false : kind;
        }
        assert kind == 3 ? true : false : "other";
        return kind;
    }

    static int assigned(int kind) {
        int before;
        final int after;
        assert (before = kind) > 0 : before = 7;
        after = kind;
        return after;
    }

    static void inTry(boolean flag) {
        for (int i = 0; i < 2; i++) {
            try {
                assert flag : "block";
                continue;
            } catch (AssertionError e) {
                System.out.println(e.getMessage());
            } finally {
                assert AssertionLog.hit("finally", i == 0) : "clause " + i;
            }
        }
    }

    static void overLines(int kind) {
        if (kind == 0) {
            assert
                kind > 5
                :
                "text"
                + kind;
        } else if (kind == 1) {
            assert AssertionLog.hit("first", true)
                && AssertionLog.hit("second", false);
        } else {
            assert kind
                > 5 :
                AssertionLog.hit(
                    "third",
                    true);
        }
    }
}

class DisabledAssertions {
    static int $assertionsDisabled = 3;

    static {
        assert AssertionLog.hit("disabled", false);
    }

    static int run(int value) {
        assert false;
        assert (value = 5) > 5 : AssertionLog.hit("disabled message", true);
        return value;
    }
}

class EarlyBase {
    static {
        EarlyDerived.test();
    }
}

class EarlyDerived extends EarlyBase {
    static void test() {
        boolean enabled = false;
        assert enabled = true;
        System.out.println(enabled ? "enabled" : "disabled");
    }
}

class NoLiveAssertion implements Serializable {
    void run(int value) {
        assert true;
        if (false) {
            assert value > 0;
        }
    }
}

class LiveAssertion implements Serializable {
    void run(int value) {
        assert value > 0;
    }
}

public class Assertions {
    static void run(int group, int kind) {
        try {
            switch (group) {
                case 0:
                    EnabledAssertions.message(kind);
                    break;
                case 1:
                    System.out.println(EnabledAssertions.constants(kind));
                    break;
                case 2:
                    System.out.println(EnabledAssertions.assigned(kind));
                    break;
                case 3:
                    EnabledAssertions.inTry(kind == 0);
                    break;
                default:
                    EnabledAssertions.overLines(kind);
            }
            System.out.println("completed");
        } catch (AssertionError e) {
            StackTraceElement frame = e.getStackTrace()[0];
            System.out.println(e + " " + frame.getMethodName() + ":" + frame.getLineNumber() + " " + e.getCause());
        }
    }

    static void identify(Class type) {
        System.out.println(type.getName() + " " + ObjectStreamClass.lookup(type).getSerialVersionUID());
    }

    public static void main(String[] args) {
        ClassLoader loader = Assertions.class.getClassLoader();
        loader.setDefaultAssertionStatus(false);
        loader.setClassAssertionStatus("EnabledAssertions", true);
        new EnabledAssertions();
        for (int kind = 0; kind < 13; kind++) {
            run(0, kind);
        }
        for (int group = 1; group < 5; group++) {
            for (int kind = 0; kind < 4; kind++) {
                run(group, kind);
            }
        }
        System.out.println(DisabledAssertions.run(1));
        EarlyDerived.test();
        identify(NoLiveAssertion.class);
        identify(LiveAssertion.class);
        System.out.println(DisabledAssertions.$assertionsDisabled);
    }
}
