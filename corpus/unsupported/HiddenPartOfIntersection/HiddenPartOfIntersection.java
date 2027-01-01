import hiding.One;
import hiding.Two;

public class HiddenPartOfIntersection {
    static String text(boolean first, One one, Two two) {
        return (first ? one : two).over("x"); // error: NJS1001
    }
}
