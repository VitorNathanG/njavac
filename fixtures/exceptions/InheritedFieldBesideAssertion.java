class FlaggedParent {
    static boolean $assertionsDisabled = true;
}

interface CheckedHalf {
    static int half(int value) {
        assert value % 2 == 0 : "odd " + value;
        return value / 2;
    }
}

interface FlaggedHalf {
    boolean $assertionsDisabled = Boolean.parseBoolean("true");

    static int half(int value) {
        assert value % 2 == 0 : "odd " + value;
        return value / 2;
    }
}

class FlaggedChild extends FlaggedParent implements CheckedHalf {
    static boolean read() {
        return $assertionsDisabled;
    }
}

class CheckedThird implements FlaggedHalf {
    static int third(int value) {
        assert value % 3 == 0 : "no multiple " + value;
        return value / 3;
    }
}

public class InheritedFieldBesideAssertion {
    public static void main(String[] args) {
        ClassLoader loader = InheritedFieldBesideAssertion.class.getClassLoader();
        loader.setDefaultAssertionStatus(true);
        System.out.println(CheckedHalf.half(4));
        try {
            System.out.println(CheckedHalf.half(5));
        } catch (AssertionError e) {
            System.out.println(e.getMessage());
        }
        try {
            System.out.println(FlaggedHalf.half(7));
        } catch (AssertionError e) {
            System.out.println(e.getMessage() + " " + FlaggedHalf.$assertionsDisabled);
        }
        try {
            System.out.println(CheckedThird.third(8));
        } catch (AssertionError e) {
            System.out.println(e.getMessage());
        }
        System.out.println(FlaggedChild.read());
        FlaggedParent.$assertionsDisabled = false;
        System.out.println(FlaggedChild.read());
    }
}
