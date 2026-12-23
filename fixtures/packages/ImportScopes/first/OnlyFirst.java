package scopes.first;

public class OnlyFirst {
    public String from() {
        return new Partly().from() + new Named().from();
    }
}

class Partly {
    String from() {
        return "hidden ";
    }
}
