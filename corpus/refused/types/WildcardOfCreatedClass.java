import java.util.ArrayList;
import java.util.List;

public class WildcardOfCreatedClass {
    public static void main(String[] args) {
        List<?> values = new ArrayList<?>(); // error: NJS0001
    }
}
