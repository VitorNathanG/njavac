public class LogicalMatResidual {
    public static void main(String[] args) {
        boolean q = false;
        boolean r = q && true;
        boolean s = q || false;
        boolean t = !q;
        boolean u = t && true;
        boolean v = t || false;
        System.out.println(r);
        System.out.println(s);
        System.out.println(u);
        System.out.println(v);
    }
}
