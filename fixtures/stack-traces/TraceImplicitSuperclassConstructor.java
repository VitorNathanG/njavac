class TraceImplicitSuperclassConstructor
    extends TraceFailingBase {
    int field = 1;

    public static void main(String[] args) {
        new TraceImplicitSuperclassConstructor();
    }
}

class TraceFailingBase {
    int value;

    TraceFailingBase() {
        value = 1 / value;
    }
}
