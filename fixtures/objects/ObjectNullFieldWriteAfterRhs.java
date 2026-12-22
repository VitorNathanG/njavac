public class ObjectNullFieldWriteAfterRhs {
    long x;

    static int rhs() {
        System.out.println("rhs");
        return 1;
    }

    public static void main(String[] args) {
        ObjectNullFieldWriteAfterRhs n = null;
        n.x = rhs();
    }
}
