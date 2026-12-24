import java.lang.invoke.MethodHandles;
import java.lang.invoke.VarHandle;

public class TraceVariableHandle {
    public static void main(String[] args) {
        int[] values = {1, 2};
        VarHandle ints = MethodHandles
            .arrayElementVarHandle(Integer.TYPE.arrayType());
        System.out.println(
            (int) ints
                .get(values, 1));
        ints
            .set(
                values,
                0,
                "text");
    }
}
