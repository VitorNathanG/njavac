package trays;

/** A generic class whose subclasses give it different type arguments. */
public class Tray<T> {
    public final String owner;

    public Tray(String owner) {
        this.owner = owner;
    }

    public class Cup {
        public T content;

        public Cup() {
        }

        public Cup(T content) {
            this.content = content;
        }

        public String owner() {
            return owner;
        }

        public void fill(T other) {
            content = other;
        }

        public static String fill(Object... all) {
            return "all " + all.length;
        }

        public class Lid {
            public T below() {
                return content;
            }
        }
    }

    public class Pair<S> {
        public final T first;
        public final S second;

        public Pair(T first, S second) {
            this.first = first;
            this.second = second;
        }
    }

    public static class Texts extends Tray<String> {
        public Texts(String owner) {
            super(owner);
        }

        public String read(Cup cup) {
            return "texts " + cup.content;
        }
    }

    public static class Numbers extends Tray<Integer> {
        public Numbers(String owner) {
            super(owner);
        }
    }
}
