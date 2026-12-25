import java.util.HashSet;
import java.util.Map;
import java.util.Properties;

/** The raw result of an overriding method converts to the parameterized one without a check. */
public class InheritanceRawResults {
    static class Names extends Properties {
        public HashSet keySet() {
            HashSet names = new HashSet();
            names.add("first");
            names.add("second");
            return names;
        }
    }

    public static void main(String[] args) {
        Names names = new Names();
        Properties properties = names;
        Map map = names;
        System.out.println(names.keySet().size());
        System.out.println(properties.keySet().size());
        System.out.println(map.keySet().contains("second"));
    }
}
