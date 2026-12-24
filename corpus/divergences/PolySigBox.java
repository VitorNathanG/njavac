import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;

public class PolySigBox {
    public static Object show(Object o) {
        return "shown " + o;
    }

    public static void main(String[] args) throws Throwable {
        MethodHandle show = MethodHandles.lookup().findStatic(
            Class.forName("PolySigBox"), "show", MethodType.genericMethodType(1));
        System.out.println(show.invoke(args.length == 0 ? 1 : "a")); // javac: error
    }
}
