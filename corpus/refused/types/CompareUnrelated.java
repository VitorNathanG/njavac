public class CompareUnrelated {
    public static void main(String[] args) {
        String s = "a";
        Thread t = null;
        System.out.println(s == t); // error: NJS0001
    }
}
