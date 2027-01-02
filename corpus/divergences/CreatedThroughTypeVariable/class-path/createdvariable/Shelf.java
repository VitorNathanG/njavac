package createdvariable;

public class Shelf<T> {
    private final T title;

    public Shelf(T title) {
        this.title = title;
    }

    public class Book {
        public T title() {
            return title;
        }
    }

    public class Page<A> {
        public T title() {
            return title;
        }
    }

    /** A value whose type is a type parameter. */
    public static class Room<S extends Shelf<String>> {
        private final S shelf;

        public Room(S shelf) {
            this.shelf = shelf;
        }

        public S shelf() {
            return shelf;
        }
    }

    public static Room<?> ofAny() {
        return new Room<>(new Shelf<>("title"));
    }
}
