package below;

public class Source<S> {
    public static Source<Object> any() {
        return new Source<>();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Task<? super S> task() {
        return new Task();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Task<? super S> runTask() {
        return new RunTask();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Task<? super S>[] tasks() {
        return new Task[] {new RunTask(), new Task()};
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Count<? super S> count() {
        return new Count();
    }
}
