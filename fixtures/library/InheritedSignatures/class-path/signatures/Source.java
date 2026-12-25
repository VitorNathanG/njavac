package signatures;

public class Source {
    static class ObjectStore implements Store<Object> {
        public String put(Object item) {
            return "put " + item;
        }

        public String all(Object... items) {
            return "all " + items.length;
        }

        public String size(Object item) {
            return "size " + item;
        }
    }

    static class ObjectPair extends PairOf<Object, Object> {
        public String join(Object first, String second) {
            return "abstract " + first + second;
        }
    }

    public static Store<? super Object> store() {
        return new ObjectStore();
    }

    @SuppressWarnings("unchecked")
    public static PairOf<? super Object, String> pair() {
        return (PairOf<Object, String>) (PairOf<?, ?>) new ObjectPair();
    }
}
