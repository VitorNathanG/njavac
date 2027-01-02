import java.util.ArrayList;
import java.util.List;

public class InstanceofBeforeEquals {
    public static void main(String[] args) {
        Object value = new ArrayList<String>();
        // A `>` that ends type arguments is always a token of its own.
        System.out.println(value instanceof List<?>==true); // javac: error
    }
}
