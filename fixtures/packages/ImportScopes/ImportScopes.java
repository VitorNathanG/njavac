import scopes.first.*;
import scopes.second.*;
import scopes.second.Named;
import scopes.second.Named;
import java.lang.*;

public class ImportScopes {
    static int scopes = 40;

    static class_like next(class_like value) {
        return value == null ? new class_like() : value;
    }

    public static void main(String[] args) {
        // A single import wins over the packages, and so does this package.
        System.out.println(new Named().from());
        System.out.println(new Own().from());
        System.out.println(new OnlyFirst().from() + new OnlySecond().from());
        // Only one of the two is accessible here.
        System.out.println(new Partly().from());
        // The package `java.lang` is one of those that are imported on demand.
        Integer number = Integer.valueOf(7);
        System.out.println(number);
        System.out.println(ImportScopes.scopes + Relay.sum());
        System.out.println(next(null).from());
    }
}

class Own {
    String from() {
        return "own";
    }
}

class class_like {
    String from() {
        return "class_like";
    }
}
