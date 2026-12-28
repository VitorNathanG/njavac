package shops;

public interface Sink<T> {
    String put(T value);
}
