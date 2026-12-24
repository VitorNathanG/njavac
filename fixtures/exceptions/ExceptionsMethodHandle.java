import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;

public class ExceptionsMethodHandle {
    static int exact(MethodHandle handle) throws Throwable {
        return (int) handle.invokeExact();
    }

    static Object converted(MethodHandle handle) throws Throwable {
        return handle.invoke();
    }

    public static void main(String[] args) throws Throwable {
        MethodHandle handle = MethodHandles.constant(Integer.TYPE, Integer.valueOf(5));
        System.out.println(exact(handle));
        System.out.println(converted(handle));
        handle.invokeExact();
    }
}
