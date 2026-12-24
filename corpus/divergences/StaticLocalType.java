public class StaticLocalType {
    public static void main(String[] args) {
        final static class Local { // error: NJP0001
            static int value = 1;
        }
        System.out.println(Local.value);
    }
}
