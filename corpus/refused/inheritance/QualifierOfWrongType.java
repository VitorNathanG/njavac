class QualifierOfWrongType {
    class Inner {
    }

    static class Nested extends Inner {
        Nested(String outer) {
            outer.super(); // error: NJS0001
        }
    }
}
