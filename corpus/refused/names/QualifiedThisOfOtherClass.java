class QualifiedThisOfOtherClass {
    class Inner {
        Object other() {
            return String.this; // error: NJS0001
        }
    }
}
