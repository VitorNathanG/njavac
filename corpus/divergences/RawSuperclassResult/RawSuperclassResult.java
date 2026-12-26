import java.util.Properties;
import results.Names;

public class RawSuperclassResult {
    static Names names = new Names();

    static class Table extends Properties {
        // `Names` is no subtype of `Set<Object>`, and it is no raw type that converts to one.
        public Names keySet() { // error: NJS0001
            return names;
        }
    }

    public static void main(String[] args) {
        System.out.println(new Table().keySet().size());
    }
}
