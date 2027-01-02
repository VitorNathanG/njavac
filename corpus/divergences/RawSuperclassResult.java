import java.util.HashSet;
import java.util.Properties;

public class RawSuperclassResult {
    static class Names extends HashSet { }

    static class Table extends Properties {
        // `Names` is no subtype of `Set<Object>`, and it is no raw type that converts to one.
        public Names keySet() { // error: NJS0001
            return new Names();
        }
    }

    public static void main(String[] args) {
        System.out.println(new Table().keySet().size());
    }
}
