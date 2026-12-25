import java.util.ArrayDeque;
import java.util.LinkedList;

public class IntersectionMembers {
    interface Named {
        String name();

        default String label() {
            return "named " + name();
        }

        String find(Object key);

        void check() throws Exception;
    }

    interface Titled extends Named {
    }

    interface Priced extends AutoCloseable {
        default String price() {
            return "price of the interface";
        }

        String find(String key);

        void close();
    }

    static class Item {
        int count;

        private String price() {
            return "price of the class";
        }

        public void check() {
            System.out.println("checked " + price());
        }
    }

    static class Book extends Item implements Titled, Priced {
        public String name() {
            return "book";
        }

        public String find(Object key) {
            return "object in book";
        }

        public String find(String key) {
            return "text in book";
        }

        public void close() {
            System.out.println("close book");
        }
    }

    static class Lamp extends Item implements Titled, Priced {
        public String name() {
            return "lamp";
        }

        public String label() {
            return "labelled " + name();
        }

        public String price() {
            return "price of the lamp";
        }

        public String find(Object key) {
            return "object in lamp";
        }

        public String find(String key) {
            return "text in lamp";
        }

        public void close() {
            System.out.println("close lamp");
        }
    }

    static class Missing extends Exception implements Named {
        public String name() {
            return "missing";
        }

        public String find(Object key) {
            return null;
        }

        public void check() {
        }
    }

    static class Broken extends Exception implements Named {
        public String name() {
            return "broken";
        }

        public String find(Object key) {
            return null;
        }

        public void check() {
        }
    }

    interface Loud {
        default String sound() {
            return "loud";
        }
    }

    interface Quiet {
        default String sound() {
            return "quiet";
        }
    }

    static class Drum implements Loud, Quiet {
        public String sound() {
            return "drum";
        }
    }

    static class Harp implements Loud, Quiet {
        public String sound() {
            return "harp";
        }
    }

    static void fail(boolean first) throws Missing, Broken {
        if (first) {
            throw new Missing();
        }
        throw new Broken();
    }

    static void use(boolean first) {
        Book book = new Book();
        Lamp lamp = new Lamp();
        System.out.println((first ? book : lamp).label());
        System.out.println((first ? book : lamp).price());
        System.out.println((first ? book : lamp).find("key") + ", " + (first ? book : lamp).find(1));
        (first ? book : lamp).check();
        (first ? book : lamp).count = 3;
        (first ? book : lamp).count += 4;
        System.out.println((first ? book : lamp).count++ + " " + book.count + " " + lamp.count);
        System.out.println((first ? new Drum() : new Harp()).sound());
        try {
            fail(first);
        } catch (Missing | Broken e) {
            System.out.println(e.label() + " " + e.getMessage());
        }
        System.out.println((first ? new ArrayDeque() : new LinkedList()).size());
        System.out.println((first ? 1 : "a").equals("a") + " " + (first ? 1 : "a").hashCode());
    }

    static class Leaking extends Exception implements Priced {
        public String find(String key) {
            return null;
        }

        public void close() {
            System.out.println("close leaking");
        }
    }

    static class Stuck extends Exception implements Priced {
        public String find(String key) {
            return null;
        }

        public void close() {
            System.out.println("close stuck");
        }
    }

    static void close(boolean first) {
        try {
            if (first) {
                throw new Leaking();
            }
            throw new Stuck();
        } catch (Leaking | Stuck e) {
            try (e) {
                System.out.println("in use");
            }
        }
    }

    public static void main(String[] args) {
        for (int turn = 0; turn < 2; turn++) {
            use(turn == 0);
            close(turn == 0);
        }
    }
}
