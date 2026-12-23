public class ClassesConstants {
    static final int BASE = ConstantsMiddle.NEXT + 1;
    static final int SAME = 1;

    static ConstantsLast log(String name) {
        System.out.print(name + " ");
        return new ConstantsLast();
    }

    static String classify(int x) {
        switch (x) {
            case ConstantsLast.FIRST:
                return "first";
            case ConstantsMiddle.NEXT:
                return "next";
            case BASE:
                return "base";
            default:
                return "other";
        }
    }

    public static void main(String[] args) {
        byte narrowed = ConstantsMiddle.SAME;
        System.out.println(BASE + " " + ConstantsMiddle.TEXT + " " + narrowed + " " + SAME);
        System.out.println(classify(1) + classify(2) + classify(3) + classify(4));
        System.out.println((ConstantsMiddle.TEXT == "n2") + " " + (ConstantsMiddle.RUNTIME == "n2"));
        System.out.println(log("static").FIRST);
        System.out.println(log("instance").own + log("field").ConstantsMiddle);
        ConstantsLast none = null;
        System.out.println(none.FIRST);
        System.out.println(none.own);
    }
}

class ConstantsMiddle {
    static final int SAME = 100;
    static final int NEXT = ConstantsLast.FIRST + 1;
    static final String TEXT = "n" + NEXT;
    static final String RUNTIME;

    static {
        String prefix = "n";
        RUNTIME = prefix + NEXT;
    }
}

class ConstantsLast {
    final int own = 5;
    static final int FIRST = 1;
    int ConstantsMiddle = 6;
}
