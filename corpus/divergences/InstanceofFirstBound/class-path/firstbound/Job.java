package firstbound;

import java.util.List;

public class Job<T extends List<String> & Runnable> {
    public T list;
}
