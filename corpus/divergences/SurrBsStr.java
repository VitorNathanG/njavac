public class SurrBsStr {
    public static void main(String[] args) {
        String s = "\uD800\\u006e";
        System.out.println("len=" + s.length() + " c0=" + Integer.toHexString(s.charAt(0)) + " c1=" + Integer.toHexString(s.charAt(1)));
    }
}
