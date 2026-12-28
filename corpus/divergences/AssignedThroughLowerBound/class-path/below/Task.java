package below;

public class Task<T extends Runnable> {
    public Runnable work;

    public Task<T> self() {
        return this;
    }
}
