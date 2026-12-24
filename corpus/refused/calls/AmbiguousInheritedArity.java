interface First {
    void m(int... all);
}

interface Second {
    void m(int... all);
}

interface Third {
    void m(int first, int... rest);
}

public class AmbiguousInheritedArity {
    interface All extends First, Second, Third {
    }

    static void call(All all) {
        all.m(1); // error: NJS0001
    }
}
