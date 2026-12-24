class QualifiedThisInStaticClass {
    static class Nested {
        Object outer() {
            return QualifiedThisInStaticClass.this; // error: NJS0001
        }
    }
}
