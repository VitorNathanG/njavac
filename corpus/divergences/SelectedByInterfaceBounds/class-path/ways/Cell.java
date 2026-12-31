package ways;

public interface Cell<T> {
    default Pack<T> of(T value) {
        return new Pack<>();
    }

    default Pack<T> all(T... values) {
        return new Pack<>();
    }
}
