public class ObjectNullFieldUpdateBeforeRhs {
    int x;

    static int rhs() {
        System.out.println("rhs");
        return 1;
    }

    public static void main(String[] args) {
        ObjectNullFieldUpdateBeforeRhs n = null;
        System.out.println("before");
        n.x += rhs();
    }
}
