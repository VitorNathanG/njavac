package parts;

import java.util.ArrayList;
import java.util.List;

public class Kit {
    public static List<String> names() {
        List<String> names = new ArrayList<String>();
        names.add("bolt");
        return names;
    }

    public static List<Integer> sizes() {
        return new ArrayList<Integer>();
    }

    public class Part {
        public final String kind;

        public Part(List<String> names) {
            kind = "names " + names.size();
        }

        public Part(Object value) {
            kind = "value " + value;
        }

        public class Label {
            public Label(int count, Comparable<Integer> size) {
                System.out.println(kind + " label " + count + " " + size.compareTo(3));
            }
        }
    }

    public class Set {
        public Set(Kit other, List<String>... groups) {
            System.out.println((other == Kit.this) + " groups " + groups.length);
        }
    }
}
