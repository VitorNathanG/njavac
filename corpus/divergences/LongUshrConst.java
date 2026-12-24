public class LongUshrConst {
    public static void main(String[] args) {
        byte b = (int)(1L >>> 1L); // javac: error
        System.out.println(b);
    }
}
