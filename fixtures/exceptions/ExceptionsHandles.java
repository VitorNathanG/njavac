import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.invoke.WrongMethodTypeException;

public class ExceptionsHandles {
    static MethodHandle find(String name) {
        try {
            MethodHandles.Lookup lookup = MethodHandles.lookup();
            MethodType type = MethodType.fromMethodDescriptorString("(I)I", null);
            return lookup.findStatic(Class.forName("java.lang.Math"), name, type);
        } catch (NoSuchMethodException | IllegalAccessException e) {
            System.out.println("not found: " + name);
            return null;
        } catch (ReflectiveOperationException e) {
            return null;
        }
    }

    static int call(MethodHandle handle, int value) {
        try {
            return (int) handle.invokeExact(value);
        } catch (WrongMethodTypeException | NullPointerException e) {
            return -1;
        } catch (ArithmeticException e) {
            return -2;
        } catch (Throwable e) {
            return -3;
        }
    }

    public static void main(String[] args) {
        MethodHandle exact = find("negateExact");
        System.out.println(call(exact, 5));
        System.out.println(call(exact, Integer.MIN_VALUE));
        System.out.println(call(find("missing"), 1));
    }
}
