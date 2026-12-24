class QualifiedThisCall {
    class Inner {
        Inner(int x) {
        }

        Inner(QualifiedThisCall outer) {
            outer.this(1); // error: NJP0001
        }
    }
}
