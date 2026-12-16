public class LogicalConstMat {
    public static void main(String[] args) {
        boolean q = false;
        boolean r1 = true && q;
        boolean r2 = q && false;
        boolean r3 = q || true;
        boolean r4 = false || q;
        boolean r5 = true || q;
        boolean r6 = false && q;
        System.out.println(r1);
        System.out.println(r2);
        System.out.println(r3);
        System.out.println(r4);
        System.out.println(r5);
        System.out.println(r6);
        q = true;
        System.out.println(true && q);
        System.out.println(q && false);
        System.out.println(q || true);
        System.out.println(false || q);
        System.out.println(true || q);
        System.out.println(false && q);
    }
}
