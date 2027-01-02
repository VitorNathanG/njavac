package sources;

import java.util.List;

public abstract class Texts implements Source<String> {
    public List<String> keep(List<String> values) {
        return values;
    }

    protected void print(List<?> values) {
        System.out.println("texts " + values.size());
    }
}
