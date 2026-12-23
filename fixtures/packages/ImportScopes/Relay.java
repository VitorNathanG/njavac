class Relay {
    static int sum() {
        return scopes.first.Counter.next() + scopes.first.Counter.next() + new scopes.second.OnlySecond().bits();
    }
}
