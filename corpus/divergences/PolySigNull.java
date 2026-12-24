import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.invoke.VarHandle;

public class PolySigNull {
    public static void main(String[] args) {
        VarHandle elements = MethodHandles.arrayElementVarHandle(
            MethodType.fromMethodDescriptorString("()[Ljava/lang/Object;", null).returnType());
        VarHandle exact = elements.withInvokeExactBehavior();
        Object[] values = new Object[2];
        Integer one = Integer.valueOf(1);
        exact.set(values, 0, args.length == 0 ? one : null);
        exact.set(values, 1, args.length == 0 ? null : null);
        System.out.println(values[0] + " " + values[1]);
    }
}
