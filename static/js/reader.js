// The Read screen: open any web page and see exactly what a chat gets from it.
// app.js calls Reader.init( me ) once it knows who is signed in.
const Reader = {
	url: "",
	cursor: null,
	method: "",

	// "" follows the site's rules, which is the automatic climb unless changed.
	methods: [ "" , "html" , "curl_cffi" , "lightpanda" , "playwright" , "playwright_firefox" , "playwright_webkit" , "patchright" , "camoucat" , "nodriver" , "zendriver" , "seleniumbase" , "desktop" , "ocr" , "live" ],

	init() {
		this.methods.forEach( ( name ) => Dom.get( "reader-method" ).append( Dom.el( "option" , { text: name || I18n.get( "reader.method_auto" ) , attrs: { value: name } } ) ) );
		Dom.show( Dom.get( "reader-panel" ) , true );
		Dom.onSubmit( Dom.get( "reader-form" ) , ( event ) => this.open( event ) );
		Dom.onPress( Dom.get( "reader-more" ) , () => this.more() );
	},

	query( path , values ) {
		return `/api/pages/${path}?${new URLSearchParams( values )}`;
	},

	async open( event ) {
		event.preventDefault();
		const values = { url: Dom.get( "reader-url" ).value.trim() };
		if ( Dom.get( "reader-whole" ).checked ) values.whole_page = "true";
		if ( Dom.get( "reader-refresh" ).checked ) values.refresh = "true";
		this.method = Dom.get( "reader-method" ).value;
		if ( this.method ) values.method = this.method;
		const page = await this.wait( values );
		this.url = values.url;
		Dom.clear( Dom.get( "reader-text" ) );
		Dom.text( Dom.get( "reader-title" ) , page.title );
		const link = Dom.get( "reader-link" );
		link.setAttribute( "href" , page.url );
		Dom.text( link , page.url );
		this.outline( page.outline );
		this.add( page );
		Dom.show( Dom.get( "reader-result" ) , true );
	},

	// A difficult site takes minutes; the server says it is still reading.
	async wait( values ) {
		for ( ;; ) {
			try {
				return await Api.request( this.query( "open" , values ) );
			} catch ( error ) {
				if ( error.code !== "still_reading" ) throw error;
				delete values.refresh;
			}
		}
	},

	async more() {
		const values = { url: this.url , cursor: this.cursor };
		if ( this.method ) values.method = this.method;
		this.add( await Api.request( this.query( "more" , values ) ) );
	},

	add( page ) {
		this.cursor = page.next_cursor;
		const facts = I18n.get( "reader.facts" )
			.replace( "{part}" , page.part )
			.replace( "{parts}" , page.parts )
			.replace( "{chars}" , page.total_chars.toLocaleString() )
			.replace( "{method}" , page.method );
		Dom.text( Dom.get( "reader-facts" ) , facts );
		const warnings = Dom.get( "reader-warnings" );
		Dom.clear( warnings );
		const lines = [ ...page.warnings , ...page.tried.map( ( one ) => `${one.method}: ${one.why}` ) ];
		lines.forEach( ( text ) => warnings.append( Dom.el( "li" , { text } ) ) );
		Dom.show( warnings.parentElement , lines.length > 0 );
		Dom.get( "reader-text" ).append( Dom.el( "div" , { class: "reader-part text-break mb-3" , text: page.text } ) );
		Dom.show( Dom.get( "reader-more" ) , page.next_cursor !== null );
	},

	outline( rows ) {
		const list = Dom.get( "reader-outline" );
		Dom.clear( list );
		rows.forEach( ( row ) => list.append( Dom.el( "li" , { text: `${row.number}. ${row.title} (${row.chars.toLocaleString()})` } ) ) );
	},
};
