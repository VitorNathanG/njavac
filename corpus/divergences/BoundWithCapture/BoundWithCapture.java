import bounds.Table;
import java.util.List;

public class BoundWithCapture {
    public static void main(String[] args) {
        Table<?, List<String>> table = null; // error: NJS0001
        System.out.println(table);
    }
}
