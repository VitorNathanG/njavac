public class CastUnrelated {
    public static void main(String[] args) {
        String s = "a";
        Thread t = (Thread) s; // error: NJS0001
    }
}
