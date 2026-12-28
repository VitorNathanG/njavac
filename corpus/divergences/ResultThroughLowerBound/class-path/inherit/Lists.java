package inherit;

import java.util.ArrayList;
import java.util.List;

public class Lists {
    public interface Raw {
        @SuppressWarnings("rawtypes")
        ArrayList list();
    }

    public interface Typed {
        List<String> list();
    }

    public interface Both<T extends ArrayList<?>> extends Raw, Typed {
    }

    static class Texts<T extends ArrayList<?>> implements Both<T> {
        public ArrayList<String> list() {
            return new ArrayList<>(List.of("text"));
        }
    }
}
