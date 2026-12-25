package signatures;

public interface StoreOf<T> {
    String put(T item);

    @SuppressWarnings("unchecked")
    String all(T... items);

    Object size(T item);
}
