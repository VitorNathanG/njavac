class OwnInstanceTooEarly {
    class Inner {
        Inner(Object value) {
        }

        Inner() {
            this(Inner.this); // error: NJS0001
        }
    }
}
