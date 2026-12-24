class FieldOfEnclosingInstance {
    int count = 1;

    static class Nested {
        int count() {
            return count; // error: NJS0001
        }
    }
}
