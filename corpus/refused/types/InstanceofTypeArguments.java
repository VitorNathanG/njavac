import java.util.ArrayList;
import java.util.List;

public class InstanceofTypeArguments {
    public static void main(String[] args) {
        Object value = new ArrayList<Integer>();
        System.out.println(value instanceof List<?>);
        System.out.println(value instanceof List<String>); // error: NJS0001
    }
}
