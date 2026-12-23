public class InheritanceInitialization {
    static int step;

    static int log(String text) {
        System.out.println(++step + " " + text);
        return step;
    }

    public static void main(String[] args) {
        log(Bottom.CONSTANT);
        log("" + Bottom.topStatic);
        new Bottom();
        new Bottom(5);
        new Bottom("text", 6L);
        new Default().show();
    }
}

class Top {
    static int topStatic = InheritanceInitialization.log("static field of top");
    int first = InheritanceInitialization.log("field of top");

    static {
        InheritanceInitialization.log("static block of top");
    }

    {
        InheritanceInitialization.log("block of top");
        show();
    }

    Top() {
        this(1);
        InheritanceInitialization.log("top");
    }

    Top(int value) {
        InheritanceInitialization.log("top with int " + value);
        show();
    }

    Top(long value) {
        InheritanceInitialization.log("top with long " + value);
        show();
    }

    void show() {
        InheritanceInitialization.log("top shown");
    }
}

class Middle extends Top {
    static final String CONSTANT = "constant";
    final int constant = 8;
    final int blank;
    double[] row = {1.5, 2.5};

    static {
        InheritanceInitialization.log("static block of middle");
    }

    Middle(int a, double b, long c) {
        super(a > 2 ? c : (long) b);
        blank = a;
        InheritanceInitialization.log("middle " + a + b + c + row.length);
    }

    Middle() {
        blank = 3;
        InheritanceInitialization.log("middle");
    }

    void show() {
        super.show();
        InheritanceInitialization.log("middle shown " + constant + blank + (row == null));
    }
}

class Bottom extends Middle {
    int early;
    int set = 4;
    String text = "text";

    static int argument(String name, int value) {
        InheritanceInitialization.log("argument " + name);
        return value;
    }

    Bottom() {
        InheritanceInitialization.log("bottom");
    }

    Bottom(int value) {
        super(argument("a", value), argument("b", 2), early = argument("c", 3));
        InheritanceInitialization.log("bottom with int " + early + set);
    }

    Bottom(String text, long value) {
        this(value > 5 ? argument(text, 1) : 2);
        this.text = text + this.text;
        InheritanceInitialization.log("bottom with text " + this.text);
    }

    void show() {
        super.show();
        InheritanceInitialization.log("bottom shown " + early + set + text);
    }
}

class Default extends Middle {
    long own = 12L + constant;

    void show() {
        InheritanceInitialization.log("default shown " + own);
    }
}
