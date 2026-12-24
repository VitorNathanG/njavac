class InnerSuperclassWithoutInstance {
    class Inner {
    }

    static class Nested extends Inner { // error: NJS0001
    }
}
