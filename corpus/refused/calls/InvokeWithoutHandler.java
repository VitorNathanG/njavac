public class InvokeWithoutHandler {
    public static void main(String[] args) {
        java.lang.invoke.MethodHandle handle = null;
        handle.invoke(); // error: NJS0001
    }
}
