class TraceSuperclassConstructor extends TraceDividingBase {
    int field = 1;

    TraceSuperclassConstructor(int value) {
        super(
            value,
            value - 4
        );
    }

    TraceSuperclassConstructor() {
        field = 2;
    }

    public static void main(String[] args) {
        TraceSuperclassConstructor made = new TraceSuperclassConstructor(5);
        System.out.println(made.field);
        new TraceSuperclassConstructor();
    }
}

class TraceDividingBase {
    TraceDividingBase(int a, int b) {
        a /= b;
    }

    TraceDividingBase() {
        this(1, 0);
    }
}
