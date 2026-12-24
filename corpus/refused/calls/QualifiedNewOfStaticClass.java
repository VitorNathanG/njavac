class QualifiedNewOfStaticClass {
    static class Nested {
    }

    void create(QualifiedNewOfStaticClass outer) {
        outer.new Nested(); // error: NJS0001
    }
}
