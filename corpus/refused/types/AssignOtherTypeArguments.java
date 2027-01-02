import java.util.ArrayList;
import java.util.List;

public class AssignOtherTypeArguments {
    public static void main(String[] args) {
        List<Integer> numbers = new ArrayList();
        List<Number> wider = numbers; // error: NJS0001
    }
}
