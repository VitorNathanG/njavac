public class LogicalMat {
    public static void main(String[] args) {
        boolean p = true;
        boolean q = false;
        boolean r = p && q;
        boolean s = p || q;
        System.out.println(r);
        System.out.println(s);
        q = true;
        System.out.println(p && q);
        p = false;
        q = false;
        System.out.println(p || q);
    }
}
