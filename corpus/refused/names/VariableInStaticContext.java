public class VariableInStaticContext {
    public static void main(String[] args) {
        final int count = 1;
        class Local {
            static int read() {
                return count; // error: NJS0001
            }
        }
        System.out.println(Local.read());
    }
}
