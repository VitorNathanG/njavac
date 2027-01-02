package cabinets;

/** A generic class with inner classes at several levels. */
public class Cabinet<T> {
    private final T label;

    public Cabinet(T label) {
        this.label = label;
    }

    public class Drawer {
        public T content = label;

        public void put(T other) {
            content = other;
        }

        public class Slot {
            public T owner() {
                return content;
            }
        }

        /** A class with a dollar sign in its name. */
        public class Slot$Lid<L> {
            public final L lid;

            public Slot$Lid(L lid) {
                this.lid = lid;
            }

            public class Knob {
                public String text() {
                    return content + " " + lid;
                }
            }
        }
    }

    public class Shelf<S> {
        public final S item;

        public Shelf(S item) {
            this.item = item;
        }
    }

    public static class Key<K> {
        public class Ring {
            public K key;
        }
    }

    /** Gives its superclass the type argument `String`. */
    public static class Named<X> extends Cabinet<String> {
        public Named(String name) {
            super(name);
        }
    }

    public static Cabinet<String>.Drawer texts() {
        return new Cabinet<>("text").new Drawer();
    }

    public static Cabinet<Integer>.Drawer numbers() {
        return new Cabinet<>(41).new Drawer();
    }

    /** A drawer that has a number although its type promises a text. */
    @SuppressWarnings("unchecked")
    public static Cabinet<String>.Drawer polluted() {
        return (Cabinet<String>.Drawer) (Object) numbers();
    }
}
