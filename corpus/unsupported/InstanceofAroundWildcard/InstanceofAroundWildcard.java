import java.util.List;
import numberlists.Lists;
import numberlists.Source;

public class InstanceofAroundWildcard {
    static boolean isLists(Source<List<? extends Number>> source) {
        Lists<Number> lists = (Lists<Number>) source;
        return source instanceof Lists<Number>; // error: NJS1001
    }
}
