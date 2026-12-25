public class ClassAsAnnotation {
    static class Override {
    }

    @Override // error: NJS0001
    public String toString() {
        return "";
    }
}
