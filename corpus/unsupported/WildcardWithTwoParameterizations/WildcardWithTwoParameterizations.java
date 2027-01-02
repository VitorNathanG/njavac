import bounds.Rows;
import java.util.List;

public class WildcardWithTwoParameterizations {
    public static void main(String[] args) {
        Rows<?, ? extends List<String>> rows = null; // error: NJS1001
    }
}
