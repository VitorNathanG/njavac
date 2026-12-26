package outside;

public class Tasks<S> {
    public static Tasks<Integer> number() {
        return new Tasks<>();
    }

    public static Tasks<String> text() {
        return new Tasks<>();
    }

    public static Tasks<Thread> thread() {
        return new Tasks<>();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Task<? super S> task() {
        return new Task();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public TextTask<? super S> textTask() {
        return new TextTask();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public NamedTask<? super S> namedTask() {
        return new NamedTask();
    }
}
