import java.util.ArrayList;
import java.util.List;

public class TypeArgumentsOfCreatedClass {
    public static void main(String[] args) {
        List<String> names = new ArrayList<String>(); // error: NJP1001
    }
}
