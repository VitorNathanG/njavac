public class ConcatSupertypeVerify {
    public static void main(String[] args) {
        Object o = "a";
        String s = "b";
        o += s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s
           + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s + s;
        System.out.println(o.toString().length());
    }
}
