package constants;

public class Ranks<T extends Rank<T>> {
    public static Ranks<? extends High> ofHigh() {
        return new Ranks<High>();
    }

    public T first() {
        return null;
    }
}
